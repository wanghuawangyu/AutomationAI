# 优化界面展示 —— 需求文档

- 需求名称：优化界面展示
- 涉及页面：Job 管理、Workflow 管理、OP 管理、运行历史页与 OP / Workflow 执行详情
- 编写日期：2026-12-05
- 关联设计：`docs/202610/20261014-2008_设计CLI工作流编排器/`（proposal-01 界面设计、proposal-02 后端设计、crud-04 Job、crud-05 运行历史）

---

## 1. 背景与目标

Job / Workflow / OP 三个管理页目前只能看对象本身配置，看不到"这个对象最近跑得怎么样"；Job 列表还保留了一列 Target，占用横向空间但信息价值有限。

本次目标：

1. Job 列表去掉 Target 列，补一列"最近运行时间"，与"最近运行结果"同源。
2. 三个管理页的展开区域统一改为"详情 / 执行历史"双标签，详情保持原样，执行历史提供最近运行记录的分页浏览入口。
3. 执行历史中的"查看"和运行历史页的名称均为真实超链接，左键当前窗口跳转、右键可新窗口打开，并可跳到对应 Run 的执行详情、定位到具体 step。
4. `job_runs` 增加 `job_name` 快照，保证 Job 被删除后历史记录仍能展示原 Job 名。
5. 优化 OP 执行详情：标题补充运行名称、执行历史下拉框并入标题行、入参/正文可折叠、输出区限高 420；无执行记录的 Workflow 节点置灰不可点。
6. OP 与 Workflow 执行详情的 `info-grid` 增加开始时间、结束时间；OP 取当前选中执行记录，Workflow 取当前 Run。

---

## 2. 范围

### 2.1 改动范围

| 层 | 文件/对象 | 改动 |
|---|---|---|
| 前端 | `resource/ui/job.html` | 列表列调整；展开区双标签；Job 执行历史 |
| 前端 | `resource/ui/workflow.html` | 展开区双标签；Workflow 执行历史；行内详情与编辑画布自适应尺寸及滚动条 |
| 前端 | `resource/ui/op.html` | 展开区双标签；OP 执行历史（step 粒度） |
| 前端 | `resource/ui/history-tabs.js` | 新增：三页共用的标签、历史表、分页、空态/错误态与请求竞态处理 |
| 前端 | `resource/ui/index.html` | 支持 `?runId=&stepId=&activationSeq=&retrySeq=` 深链打开运行详情；OP 执行详情标题/折叠/输出高度调整；OP / Workflow 详情 info-grid 增加起止时间；Workflow 执行详情画布宽度自适应 |
| 前端 | `resource/ui/workflow-canvas.js`、`workflow-canvas.css` | 运行态无执行记录节点置灰、不可点击 |
| 前端 | `resource/ui/api.js` | 不改；历史逻辑放入 `history-tabs.js`，复用现有请求与格式化函数 |
| 后端 | `resource/schema.sql` | `job_runs` 增加 `job_name TEXT`，新增历史查询索引 |
| 后端 | `src/main.rs` | 启动迁移：补列 + 回填 |
| 后端 | `src/engine.rs` | 创建 Run 时写入 `job_name` |
| 后端 | `src/repo/run.rs` | Run 查询/映射返回 `jobName` |
| 后端 | `src/repo/history.rs` | 新增：三个历史分页查询与 count |
| 后端 | `src/api/history.rs` | 新增：三个历史分页接口 |
| 后端 | `src/api/mod.rs` | 注册三个历史接口路由 |

新增三个只读历史分页接口：`GET /api/jobs/:id/runs`、`GET /api/workflows/:id/runs`、`GET /api/ops/:id/runs`；不复用 `GET /api/runs` 做前端过滤分页。

### 2.2 不改动范围

- 不修改 `GET /api/runs` 与 `GET /api/runs/:id` 的查询、分页行为；仅增加 `jobName` 字段。
- 不改运行引擎的执行语义、重试/重跑逻辑。
- 不改三个页面详情区的字段与内容（只迁移容器）。
- 不改现有列表（非执行历史）的筛选、搜索、分页、CRUD、运行、导出等行为。

---

## 3. 现状与差距

| 现状 | 差距 |
|---|---|
| Job 列表有 Target 列，展示 `OP/Workflow 名称 v版本` | 需求要求删除 |
| Job 列表只有"最近运行结果"，无最近开始时间 | 需新增"最近运行时间" |
| 三个页面展开后直接是详情表格 | 需改为"详情 / 执行历史"双标签 |
| 执行历史只在独立"运行历史"页（index.html） | 管理页内无法就地查看对象历史 |
| `job_runs` 只有 `job_id`，无 Job 名快照；`run.name` 对持久 Job 恰好等于 Job 名，但语义是"运行名称"，Job 删除后无法区分 | 需新增 `job_name` 快照并对外返回 `jobName` |

---

## 4. 详细需求

### 4.1 Job 管理页

#### 4.1.1 列表列调整

- 删除 `Target` 列及其单元格。
- 新增 `最近运行时间` 列，位置放在 `最近运行结果` 之后。
- 列宽重新分配，保证名称、工作区、操作列不挤压；建议：

| 列 | 建议宽度 |
|---|---|
| 名称 | 16% |
| 工作区 | 10% |
| 触发方式 | 9% |
| 是否启用 | 8% |
| 最近运行结果 | 10% |
| 最近运行时间 | 11% |
| 最后更新时间 | 12% |
| 操作 | 24% |

#### 4.1.2 最近运行时间

- 数据来源：`job.lastRun.startedAtMs`，与"最近运行结果"使用同一个 `lastRun` 摘要。
- 展示格式：与现有时间列一致（`fmtTime`）。
- 最新一次运行尚未开始（`startedAtMs` 为空）时显示 `-`。
- 无任何运行记录时显示 `-`。

#### 4.1.3 展开区标签

- 展开行容器顶部增加标签栏：`详情`（默认选中） / `执行历史`。
- `详情` 标签内容 = 现有 Job 详情，原字段与顺序不变。
- `执行历史` 标签内容见 4.1.4。
- 每次展开新行默认停在 `详情`；每次切到 `执行历史` 都重置到第 1 页并实时请求一次，不使用缓存、不轮询。
- 同一时间只展开一行，展开新行自动收起旧行（沿用现有行为）。

#### 4.1.4 Job 执行历史

| 项 | 口径 |
|---|---|
| 数据范围 | 该 `jobId` 的全部运行记录，含 `waiting / running / terminating / success / failed / timeout / cancelled` |
| 排序 | 按开始时间倒序；未开始的记录用 `createdAtMs` 参与排序 |
| 分页 | 后端分页，接口参数 `page`（默认 1）/`pageSize`（前端固定 5），响应 `{items,total,page,pageSize}`；显示“上一页 / 下一页 + 第 x/y 页 + 共 n 条” |
| 列 | 开始时间、触发方式、结果、耗时、操作 |
| 开始时间 | `run.startedAtMs`；为空显示 `-` |
| 触发方式 | 复用 `triggerTextOf()`：手动 / 定时 / 重试；未知值按现有兜底文案 |
| 结果 | 状态徽标：成功 / 失败 / 超时 / 已取消 / 等待中 / 运行中 / 终止中 |
| 耗时 | `run.durationMs` 转秒（保留 1 位小数）；为空显示 `-` |
| 操作 | 仅一个 `查看` 按钮 |

### 4.2 Workflow 管理页

#### 4.2.1 展开区标签

- 同 4.1.3：`详情`（默认） / `执行历史`，详情内容原样迁入。

#### 4.2.2 Workflow 执行历史

| 项 | 口径 |
|---|---|
| 数据范围 | 该 `workflowId` 的全部运行记录（含未结束状态） |
| 排序 | 按开始时间倒序；未开始的用 `createdAtMs` 参与排序 |
| 分页 | 后端分页，`page` / `pageSize`（前端固定 5） |
| 列 | Job 名称、开始时间、结果、耗时、操作 |
| Job 名称 | `run.jobName` 非空 → 展示快照（单次 OP / Workflow 为对象名称）；为空且 `jobKind=virtual` → `单次执行`（历史异常 / Job 删除后重跑）；其他空值（异常持久运行）→ `-` |
| 开始时间 | `run.startedAtMs`；为空 `-` |
| 结果 / 耗时 | 同 Job 执行历史口径 |
| 操作 | 仅 `查看`，跳该 Run 的 Workflow 执行详情 |

### 4.3 OP 管理页

#### 4.3.1 展开区标签

- 同 4.1.3：`详情`（默认） / `执行历史`，详情内容原样迁入。

#### 4.3.2 OP 执行历史（step 粒度）

| 项 | 口径 |
|---|---|
| 数据范围 | 全部 Run 中 `step.opId === 当前 OP` 的**每一条 step 执行记录**；同一 Run 内循环/重试执行多次则出现多行 |
| 排序 | 按 step `startedAtMs` 倒序；为空时用 step 的 `createdAtMs` 参与排序；同时间用 `activationSeq`、`retrySeq` 倒序兜底 |
| 分页 | 后端分页，`page` / `pageSize`（前端固定 5） |
| 列 | Job 名称、开始时间、结果、耗时、操作 |
| Job 名称 | 所属 Run 的 `jobName` 非空 → 快照（单次 OP / Workflow 为对象名称）；为空且 `jobKind=virtual` → `单次执行`（历史异常 / Job 删除后重跑）；其他空值（异常持久运行）→ `-` |
| 开始时间 | 该 step 记录的 `startedAtMs`；为空 `-` |
| 结果 | 该 step 记录的 `status` 徽标 |
| 耗时 | 该 step 记录的 `durationMs` |
| 操作 | 仅 `查看`：跳所属 Run 详情并定位该 step，URL 带 `stepId/activationSeq/retrySeq` |

说明：

- OP 单次运行（`target.kind = op`）→ OP 执行详情；
- Workflow 内调用（`target.kind = workflow`）→ Workflow 执行详情；
- 同一 step 存在多条 retry 记录时，`查看` 需按 `(stepId, activationSeq, retrySeq)` 精确定位。

### 4.4 "查看"与名称跳转

新增深链：

```text
index.html?runId=<runId>&stepId=<stepId>&activationSeq=<a>&retrySeq=<r>
```

- 页面加载后按 `runId` 找到 Run：
  - `target.kind = op` → 打开 OP 执行详情（`view-op-detail`）；
  - `target.kind = workflow` → 打开 Workflow 执行详情（`view-wf-detail`）。
- 带 `stepId` 时：
  - 按 `(stepId, activationSeq, retrySeq)` 选中执行记录；
  - 该 step 存在但记录不存在时，回退到该 step 最新一条记录；
  - `stepId` 本身不存在时，回退到该 Run 的默认（最新）step 记录。
- 不带 `stepId` 时按现有默认（最新记录）展示。
- 跳转后 URL 保留参数，刷新可复现。

入口形态：

- 三个管理页执行历史的“查看”必须是 `<a href>` 超链接，不能只用按钮 + JS 跳转；
  - Job / Workflow 历史：`index.html?runId=<runId>`；
  - OP 历史：`index.html?runId=<runId>&stepId=<stepId>&activationSeq=<a>&retrySeq=<r>`。
- 运行历史页（`index.html`）名称列同样改为 `<a href="index.html?runId=<runId>">`；OP / Workflow 均按 Run 进入，OP 默认选中最新 step。
- 两类入口都使用浏览器原生链接行为：左键默认当前窗口打开，右键菜单可“在新窗口/新标签页打开”。

详情内联动：

- 在 Workflow 画布点击某个 OP 节点后，URL 同步补上该节点的 `stepId`，并写入当前展示记录的 `activationSeq/retrySeq`；
- 在节点详情切换“第 N 次执行”时，URL 同步更新 `activationSeq/retrySeq`；
- 同步使用 `history.replaceState` 更新当前地址，不新增浏览器历史记录、不刷新页面；刷新后仍能回到当前节点与执行记录。

### 4.5 执行详情布局（OP / Workflow）

#### 4.5.1 标题与运行名称

- 标题格式固定为：`执行详情: <targetname>(<run_name>)`。
- `<targetname>` 取当前 OP 名称（`opDetailName`）。
- `<run_name>` 取运行历史列表“名称”列的 `run.name`。
- 没有对应 Run 时，括号内显示 `-`，即 `执行详情: <targetname>(-)`。
- 只调整 OP 执行详情；Workflow 执行详情标题不变。

#### 4.5.2 执行历史下拉框

- 删除原“执行历史”独立区块及其标题，把下拉框放到标题同一行。
- 下拉框紧跟标题，左对齐，与标题之间留约 2 个字符的间距。
- 窄屏允许整体换行，不横向溢出。
- 没有执行记录的节点不进入 OP 执行详情，因此正常路径下不会出现“（无执行记录）”的详情页。

#### 4.5.3 入参与正文折叠

- “入参”“正文”两个区块默认折叠，只保留区块标题与展开图标。
- 两个区块各自独立控制，互不影响。
- 折叠时图标为 `▶`（展开），展开后为 `▼`（折叠）。
- 每次进入节点详情默认折叠；同一节点内每次切换“第 N 次执行”也重新折叠。
- 折叠只影响展示，不改变入参表格、正文内容及渲染数据。

#### 4.5.4 输出区域高度

- 仅“输出”区域的最大高度从 280 调整为 420；正文仍保持 280。
- 内容高度小于 420 时，按实际内容高度渲染，不强制撑满。
- 内容高度超过 420 时，输出容器高度固定为 420，并在容器内部显示纵向滚动条。
- 滚动不影响页面其他区域布局。

#### 4.5.5 无执行记录节点

- Workflow 运行详情中，某 OP 节点在本 Run 内没有任何 StepRecord 时，该节点置灰。
- 置灰节点不可点击、不可进入 OP 执行详情；鼠标样式为不可点击。
- 有 StepRecord 的节点（含 waiting/running 等状态）保持原有状态配色和可点击行为。

#### 4.5.6 开始与结束时间

- OP 执行详情：`info-grid` 增加“开始时间”“结束时间”，取当前选中 StepRecord 的 `startedAtMs`、`finishedAtMs`；切换“第 N 次执行”时同步更新。
- Workflow 执行详情：`info-grid` 增加“开始时间”“结束时间”，取当前 Run 的 `startedAtMs`、`finishedAtMs`。
- 两个时间字段放在“耗时”之后，顺序固定为“状态 → 耗时 → 开始时间 → 结束时间 → 工作区”。
- 时间按本地时区展示，格式为 `YYYY-MM-DD HH:mm:ss`。
- 字段为空或非法时统一显示 `-`，不显示“未开始/进行中”等状态文案。

### 4.6 交互与展示细节

- 标签栏样式与现有页面风格一致，选中态清晰。
- 执行历史首次切到该标签时才渲染；此后每次切回都重新请求当前对象第 1 页，不使用缓存。
- 空态文案：`暂无执行记录`。
- 分页控件在数据 ≤ 5 条时隐藏或禁用（与现有列表分页风格一致）。
- 结果列沿用现有徽标组件与颜色，不新增状态。
- 时间统一本地时区展示，格式与现有 `fmtTime` 一致。
- OP 执行详情标题、折叠图标、输出滚动条与现有页面风格一致，不引入外部依赖。

### 4.7 Workflow 画布展示

- 适用范围：Workflow 列表行内查看详情、Workflow 编辑界面、Workflow 执行详情。
- 本次 600px 容器、1.5 倍宽 / 832px 高画布与双滚动条只改 Workflow 编辑界面；行内查看详情、执行详情保持原规则，不扩散改动。
- 画布 OP 节点标题展示关联 OP 名称，不展示 `node_xxx`；OP 已删除时展示「OP 已删除」。OP 节点宽度按标题实际宽度在 130~260px 自适应。
- 行内查看与执行详情：画布宽度取所在容器可用宽度与全部节点右边界（含实际节点标题宽度 + 24px 留白）中的较大值；超过容器时显示水平滚动条。
- 编辑界面：容器高度保持 600px 不变，画布宽度预设为 `.dag-scroll` 可用宽度的 1.5 倍、高度保持 832px；节点内容超出预设时继续按实际右/下边界扩大。
- 编辑界面画布始终大于容器，因此始终显示水平、垂直滚动条；节点拖动上限为该预设画布边界，节点可直接拖到原容器边界之外，不需要拖动过程中动态扩展画布。
- 编辑界面为画布预留右侧 320px 节点详情面板，行内查看详情为画布预留右侧 260px 节点配置面板；画布宽度按扣除面板后的中间区域计算，不覆盖或挤压详情区域。
- 行内查看详情容器默认高度 400px；画布高度至少 400px。节点实际占用高度超过 400px 时，容器高度不变，画布自动增高，并显示始终可见的垂直滚动条。
- 窗口尺寸变化、拖拽调整编辑界面节点面板宽度后，画布预设尺寸与滚动条同步重算。

---

## 5. 数据与接口变更

### 5.1 表结构

```sql
-- job_runs
job_name TEXT   -- 运行创建时的 Job 名快照；单次 OP/Workflow 为对象名称，Job 已删除后的重跑/重试为 NULL
```

新库由 `resource/schema.sql` 直接建出；存量库由启动迁移补列。

### 5.2 存量迁移与回填

启动时执行（幂等）：

```rust
repo::ensure_column(&conn, "job_runs", "job_name", "TEXT");
```

回填：

```sql
UPDATE job_runs
SET job_name = COALESCE(
  (SELECT name FROM jobs WHERE jobs.job_id = job_runs.job_id),
  name
)
WHERE job_kind = 'persistent' AND (job_name IS NULL OR job_name = '');

UPDATE job_runs
SET job_name = COALESCE(NULLIF(target_name, ''), name)
WHERE job_kind = 'virtual'
  AND triggered_by IN ('single_op', 'single_workflow')
  AND (job_name IS NULL OR job_name = '');
```

- 优先取当前 Job 名；
- Job 已删除时，用该 Run 的 `name` 回填（持久运行的 `name` 在创建时就是 Job 名）；
- 单次 OP / Workflow 的虚拟运行用 `target_name`（其次 `name`）回填；Job 删除后的重跑/重试保持 `NULL`。

### 5.3 写入

| 创建入口 | job_name |
|---|---|
| `create_run_for_job`（持久 Job 手动/定时/重试） | 创建时的 `job.name` |
| `create_virtual_run`（single_op / single_workflow） | 对象名称（OP/Workflow 的 `name`） |
| `create_virtual_run`（Job 已删除后的 rerun/retry） | `NULL` |

### 5.4 接口字段

`GET /api/runs`、`GET /api/runs/:id` 的 Run JSON 增加：

```json
{
  "jobName": "夜间构建"
}
```

- 持久运行：快照名；
- 单次 OP / Workflow：对象名称；
- Job 删除后的虚拟重跑/重试：`null`。

前端"Job 名称"列只读 `run.jobName`，不再用 `run.name` 推断。

### 5.5 执行历史接口

| 接口 | 过滤条件 | 返回粒度 |
|---|---|---|
| `GET /api/jobs/:id/runs` | `job_runs.job_id = :id` | 一行一个 Run |
| `GET /api/workflows/:id/runs` | `target_kind='workflow' AND target_id = :id` | 一行一个 Run |
| `GET /api/ops/:id/runs` | `step_records.op_id = :id`，JOIN `job_runs` | 一行一条 step 执行记录 |

三个接口统一参数与响应：

- 请求：`page`（默认 1，≥1）、`pageSize`（默认 5，1~100；前端固定传 5）；
- 响应：`{items,total,page,pageSize}`；
- 三个接口返回项均包含 `jobName`、`jobKind`；OP 返回项为扁平结构，额外包含 `runId`、`stepId`、`activationSeq`、`retrySeq` 及 `run*` / `step*` 字段；
- 参数非法返回 400 `VALIDATION_ERROR`；对象不存在返回 404 `JOB_NOT_FOUND` / `WORKFLOW_NOT_FOUND` / `OP_NOT_FOUND`；查询失败返回 500 `INTERNAL_ERROR`。

---

## 6. 约束

1. 执行历史使用后端分页，接口 `page/pageSize`，前端每页固定 5 条。
2. 新增三个只读历史查询接口（§5.5）；不引入新的运行状态或触发方式。
3. 详情区内容与字段顺序保持现状。
4. 列表搜索规则不变（Job 搜索仍可匹配 Target 名称，只是不展示 Target 列；不得删除 `target_name` 搜索条件）。
5. 所有历史展示为只读，不提供重跑/重试/终止入口。
6. 时间格式、状态徽标、分页样式复用现有实现，保持视觉一致。

---

## 7. 验收标准

### 7.1 Job 列表

1. 表头不再出现 `Target`，原 Target 单元格不再渲染。
2. 出现 `最近运行时间` 列，值与"最近运行结果"来自同一条 `lastRun`。
3. 最新运行未开始或无运行时显示 `-`。

### 7.2 三页展开区

4. 展开任一行均出现 `详情` / `执行历史` 标签，默认 `详情`。
5. `详情` 内容与改动前一致（字段、顺序、值均不变）。
6. 每次切到执行历史都触发一次实时请求（page=1），不使用缓存；不丢失当前展开行。

### 7.3 执行历史

7. 三个页面的列严格为需求指定列，无多余列。
8. 均按开始时间倒序，后端分页每页 5 条，可翻页，页码与总数正确。
9. `waiting / running / terminating` 记录可见，状态徽标正确。
10. Job 历史触发方式映射正确（手动/定时/重试）。
11. Workflow 历史：Job 运行显示快照名，单次运行显示 OP/Workflow 名称；持久运行快照为空（异常数据）显示 `-`。
12. OP 历史：按 step 记录出行；同一 Run 内同一 OP 执行多次出现多行；Job 名称规则同第 11 条。
13. OP 历史的结果/开始时间/耗时取该 step 记录，而不是整个 Run。

### 7.4 查看跳转

14. Job 历史"查看"打开对应 Run 详情。
15. Workflow 历史"查看"打开对应 Workflow 执行详情。
16. OP 历史"查看"打开所属 Run 详情并选中对应 step 记录（含 retry 区分）。
17. 刷新深链页面仍能复现同一 Run / step。
18. 执行历史“查看”和运行历史页名称均为 `<a href>`：左键当前窗口打开，右键可新窗口打开。
19. 运行历史页名称链接至少包含 `runId`；OP 进入后默认选中该 Run 最新 step。

### 7.5 job_name 快照

18. 持久 Job 运行创建后，`job_runs.job_name` 等于当时 Job 名。
19. 单次 OP / 单次 Workflow 运行的 `job_kind=virtual`、`job_name` 为对象名称，接口 `jobKind=virtual`、`jobName` 非空。
20. 删除 Job 后，Workflow / OP 页面的执行历史仍显示原 Job 名。
21. 存量库启动后，历史持久运行的 `job_name`（含 `NULL` 或空字符串）已回填成功。
22. 存量库启动后，直接执行 OP / Workflow 的虚拟运行 `job_name` 回填为对象名称。

### 7.6 执行详情布局（OP / Workflow）

- 标题展示 `执行详情: <targetname>(<run_name>)`；无 Run 时括号内为 `-`。
- 执行历史下拉框位于标题同一行、标题后约 2 字符处，原“执行历史”区块消失。
- 入参、正文默认折叠；分别点击图标可独立展开/折叠；切换“第 N 次执行”后恢复折叠。
- 输出区最大高度 420：短内容按实际高度，长内容出现容器内滚动条；正文仍为 280。
- Workflow 画布中无执行记录的 OP 节点置灰且不可点击。
- OP 执行详情在“耗时”后展示开始时间、结束时间，取当前选中 StepRecord；切换记录时同步变化。
- Workflow 执行详情在“耗时”后展示开始时间、结束时间，取当前 Run。
- 时间格式为 `YYYY-MM-DD HH:mm:ss`；缺失或非法值显示 `-`。

### 7.7 回归

22. 三个页面的新建/编辑/删除/复制/导出/运行等原有功能不受影响。
23. `cargo test` 全量通过；`tests/ui` 现有用例全量通过。

### 7.8 Workflow 画布展示

- 编辑页容器高度保持 600px；画布宽度不小于 `.dag-scroll` 可用宽度的 1.5 倍，高度保持 832px；容器内始终显示水平、垂直滚动条。
- 编辑页节点可拖动到原容器边界之外，最大位置由预设画布边界限制；节点内容超出预设时画布继续扩大，节点不被裁切。
- 行内查看详情默认容器高度为 400px，画布高度不小于 400px；节点超出时画布增高、容器不变。
- 节点宽度或高度超出容器时，可分别在容器内水平、垂直滚动，节点不被裁切。
- 画布宽度只使用中间可用区域，右侧节点详情面板（编辑 320px / 行内查看 260px）始终完整可见。
- 宽屏时编辑页仍保留预设余量，不把节点横向拉伸；窄屏时水平滚动条可查看最右节点。

---

## 8. 测试建议

| 类型 | 用例 |
|---|---|
| 接口 | 三个历史接口的分页、排序、参数校验、404 与 `jobName`/`jobKind` 字段 |
| 迁移 | 用旧库（无 `job_name`）启动，断言补列成功且持久历史（含空字符串）已回填 |
| 页面 | Job 列表无 Target；最近运行时间与最近运行结果同源；搜索仍匹配 Target 名称 |
| 页面 | 三页展开切换标签；执行历史 5 条分页、倒序、列严格符合需求 |
| 页面 | 构造 waiting/running/terminating 记录，断言状态与开始时间展示 |
| 页面 | OP 详情切换“第 N 次执行”，开始/结束时间随选中 StepRecord 变化 |
| 页面 | Workflow 详情开始/结束时间取当前 Run；缺失时为 `-` |
| 页面 | Job 历史触发方式映射正确 |
| 页面 | OP 历史多 retry 记录，查看能定位到指定 activation/retry |
| 页面 | 删除 Job 后在 Workflow / OP 页面查看历史，Job 名称仍为快照名 |
| 回归 | 现有 `tests/ui` 全量执行 |

---

## 9. 风险与应对

| 风险 | 影响 | 应对 |
|---|---|---|
| 历史数据量增长，分页查询变慢 | 切标签/翻页等待 | 对象索引 + `LIMIT`；`pageSize` 上限 100；后续可改游标分页 |
| OP 历史按 step 出行，数据量可能远大于 Run 数 | 分页查询耗时 | `idx_steps_op` 先过滤；单页 5 条；不对全量数据做前端索引 |
| 老 Run 的 `job_name` 回填依赖当前 Job 名或 `name` | 极端情况下快照名与历史真实名不一致 | 回填优先当前 Job 名，其次 `name`；新 Run 一律写创建时快照 |
| 同一 step 多条 retry 记录时间相同 | 查看定位不准确 | 用 `(stepId, activationSeq, retrySeq)` 三元组精确定位 |
| 深链参数被手工篡改 | 页面报错 | `runId` 不存在时回退运行历史列表并提示；`stepId` 不存在时回退该 Run 默认记录；记录不存在时回退该 step 最新记录 |
| 每次切标签实时请求，弱网或大库时体验下降 | 加载等待 | 加载态 + 错误重试 + 请求序号竞态保护 |

---

## 10. 已确认决策

| 决策点 | 结论 |
|---|---|
| OP 执行历史粒度 | 按 step 执行记录出行（同一 Run 多次执行多行） |
| "查看"行为 | 跳转所属 Run 的执行详情并定位 step |
| 历史范围 | 全部历史，后端分页（`page/pageSize`） |
| 历史接口 | 三个专用只读接口，不复用 `GET /api/runs` 做前端过滤分页 |
| 刷新策略 | 每次切到执行历史实时请求一次，不缓存、不轮询 |
| 未结束运行 | 包含（waiting / running / terminating） |
| Job 名称来源 | `job_runs.job_name` 快照；单次 OP/Workflow 为对象名称，Job 删除后重跑等空快照虚拟运行显示"单次执行"；异常空快照显示 `-` |
| `最近运行时间` 位置 | 放在"最近运行结果"之后 |
| 展开默认标签 | `详情` |
| 执行详情时间粒度 | OP 取当前选中 StepRecord；Workflow 取当前 Run |
| 时间字段位置 | “耗时”之后，顺序为开始时间、结束时间 |
| 时间缺失文案 | 统一显示 `-` |
| 编辑画布扩展策略 | 容器保持 600px；画布宽度为容器 1.5 倍、高度固定 832px，内容超出继续扩展；始终显示水平/垂直滚动条，不在拖动中动态扩展 |

---

## 11. 实施拆分建议

1. 后端：加列 + 迁移回填 + 写入 + 三个历史查询接口 + Run 字段。
2. 前端公共：`history-tabs.js` 的标签、历史表、分页、空态/错误态、请求竞态；深链解析。
3. Job 页：删 Target、加最近运行时间、双标签、执行历史，保留 Target 名称搜索。
4. Workflow 页：双标签、执行历史。
5. OP 页：双标签、step 粒度执行历史。
6. 验证：单测、接口测试、UI 自动化与手工用例（含删除 Job 场景）。

## 补充（2026-12-11）

### 补充 1：OP 编辑区正文固定高度

- [新增] OP 编辑界面的正文输入控件（实际实现为 `textarea#contentArea`，不是 `div`）高度固定为 `540px`；不再根据脚本内容自动调整高度。
- [新增] 内容渲染高度不足 `540px` 时仍保持 `540px`；超过 `540px` 时在控件内部显示纵向滚动条。
- [新增] 固定高度后禁用 `textarea` 的手动纵向拖拽，避免用户把高度拖离 `540px`。
- [新增] 该约束只作用于 OP 编辑区，不改变 OP 执行详情正文原有的 `max-height:280px`。

### 补充 2：脚本换行兼容 CRLF 与 LF

- [新增] OP 管理页展开详情中的“正文”和 OP 执行详情中的“正文”，在展示前统一把 `CRLF`（`\r\n`）与单独的 `CR`（`\r`）归一化为 `LF`（`\n`）。
- [新增] 两处正文均按预格式化文本渲染，保留连续空格和换行；`CRLF` 与 `LF` 脚本都必须按实际行显示，不得折叠成一行。
- [新增] OP 执行详情切换“第 N 次执行”时，正文同步切换为所选 StepRecord 的 `bodySnapshot`，与入参、出参、起止时间保持一致。
- [新增] “查看 vX 定义”弹窗展示的脚本文本使用同一归一化规则，避免 CRLF 在弹窗中产生异常空行。

### 补充 3：范围边界

- 本次不改变 OP 编辑控件的类型，仍使用 `textarea`；不改变保存请求、接口字段和数据库结构。
- 本次不调整 OP 执行详情正文的 `280px` 最大高度，也不调整输出区的 `420px` 上限。
- 本次不新增前端构建步骤或外部依赖，沿用 `resource/ui/` 静态页面与原生 JS。

## 待确认

- 截至 2026-12-11，无阻塞性待确认项；`540px` 固定高度、禁用纵向拖拽、两处正文换行归一化及执行历史切换同步正文均已在本次确认范围内。
