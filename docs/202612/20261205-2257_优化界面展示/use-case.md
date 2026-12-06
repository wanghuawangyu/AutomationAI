# 优化界面展示 —— Use Case

- 需求目录：`docs/202612/20261205-2257_优化界面展示/`
- 关联文档：`proposal.md`、`design.md`
- 编写日期：2026-12-06

> 本文描述系统交互方式；字段与接口细节以 `design.md` 为准。

---

## 1. 参与者

| 参与者 | 说明 |
|---|---|
| 用户 | 本地使用系统的开发者/运维人员，通过浏览器操作三个管理页 |
| 管理页 | `job.html` / `workflow.html` / `op.html` |
| 历史组件 | `history-tabs.js`，负责标签、表格、分页与请求 |
| 后端 API | axum 单体，访问 SQLite |
| 运行详情页 | `index.html`，展示 OP / Workflow 运行详情 |

---

## 2. 用例总览

| 编号 | 名称 | 主要参与者 | 关联设计 |
|---|---|---|---|
| UC-01 | 查看 Job 执行历史 | 用户 | design §4.1、§5.2 |
| UC-02 | 查看 Workflow 执行历史 | 用户 | design §4.1、§5.3 |
| UC-03 | 查看 OP 执行历史（step 粒度） | 用户 | design §4.1、§5.4 |
| UC-04 | 执行历史翻页 | 用户 | design §4.2、§5.1 |
| UC-05 | 从执行历史查看运行详情 | 用户 | design §4.3 |
| UC-06 | Job 删除后查看历史 | 用户 | design §6.3、§6.4 |
| UC-07 | 存量库升级 | 运维/系统 | design §6.3、§11 |
| UC-08 | 历史加载失败与重试 | 用户 | design §8 |

---

## 3. UC-01 查看 Job 执行历史

**前置条件**

- 系统已启动，Job 列表已加载。
- 目标 Job 存在。

**主流程**

1. 用户在 Job 列表点击某行，行展开，默认显示“详情”标签。
2. 用户点击“执行历史”标签。
3. 历史组件重置到第 1 页，显示加载态。
4. 组件请求 `GET /api/jobs/:id/runs?page=1&pageSize=5`。
5. 后端校验 Job 存在与分页参数，查询 `job_runs` 并返回 `{items,total,page,pageSize}`。
6. 组件渲染 5 行：开始时间、触发方式、结果、耗时、操作（查看）。
7. 若 `total > 5`，显示分页控件与总页数。

**后置条件**

- 历史区展示当前页数据；详情区内容保持不变。

**异常流程**

- Job 不存在：接口返回 404 `JOB_NOT_FOUND`，组件显示“对象不存在或已删除”。
- 请求失败：显示错误条 + “重试”。
- 最新运行未开始：开始时间显示 `—`。

---

## 4. UC-02 查看 Workflow 执行历史

**前置条件**

- 目标 Workflow 存在。

**主流程**

1. 用户展开 Workflow 行，点击“执行历史”；组件重置 `page=1` 并实时请求。
2. 组件请求 `GET /api/workflows/:id/runs?page=1&pageSize=5`。
3. 后端按 `target_kind='workflow' AND target_id=:id` 查询并分页。
4. 组件渲染：Job 名称、开始时间、结果、耗时、操作。
5. Job 名称取 `jobName` 快照；单次 OP/Workflow 显示对象名称；为空且 `jobKind=virtual` 显示“单次执行”；`jobKind=persistent` 的异常空快照显示 `—`。

**异常流程**

- Workflow 不存在：404 `WORKFLOW_NOT_FOUND`。
- 单次 OP/Workflow：正常展示对象名称；仅 Job 删除后的虚拟重跑/重试等无名称场景展示“单次执行”，不视为错误。

---

## 5. UC-03 查看 OP 执行历史（step 粒度）

**前置条件**

- 目标 OP 存在。
- 该 OP 可能被多个 Run 调用，同一 Run 内可能执行多次。

**主流程**

1. 用户展开 OP 行，点击“执行历史”；组件重置 `page=1` 并实时请求。
2. 组件请求 `GET /api/ops/:id/runs?page=1&pageSize=5`。
3. 后端执行 `step_records JOIN job_runs`，按 `op_id` 过滤，按 step 开始时间倒序分页。
4. 每行对应一次 step 执行记录，组件渲染：Job 名称、开始时间、结果、耗时、操作。
5. 同一 Run 的多次执行分别成行；`activationSeq` / `retrySeq` 仅用于“查看”定位，不展示。
6. Job 名称取所属 Run 的 `jobName` 快照；单次 OP/Workflow 显示对象名称；为空且 `jobKind=virtual` 显示“单次执行”；`jobKind=persistent` 的异常空快照显示 `—`。

**异常流程**

- OP 不存在：404 `OP_NOT_FOUND`。
- step 尚未开始：开始时间显示 `—`；结果按 step 状态展示。

---

## 6. UC-04 执行历史翻页

**前置条件**

- 当前对象历史总数大于 5。

**主流程**

1. 用户点击“下一页”或“上一页”。
2. 组件计算目标页，禁用分页按钮并显示加载态。
3. 组件请求同一接口的 `page=N`。
4. 后端返回该页数据；组件校验请求序号，丢弃过期响应。
5. 组件渲染新页，更新“第 x/y 页 / 共 n 条”。

**异常流程**

- 分页按钮按 `total` 计算并禁用边界，正常操作不会请求超末页；若接口异常返回空 `items`，展示空态并保留 `total`，不自动回退。
- 请求失败：保留当前页数据，显示错误条 + 重试。

---

## 7. UC-05 从执行历史查看运行详情

**前置条件**

- 执行历史某行存在 `runId`；OP 历史行还带 `stepId`、`activationSeq`、`retrySeq`。

**主流程**

1. 用户左键点击某行“查看”（该入口是 `<a href>` 超链接，右键可新窗口打开）。
2. 管理页在当前标签页打开：
   `index.html?runId=<runId>&stepId=<stepId>&activationSeq=<a>&retrySeq=<r>`（Job / Workflow 历史只带 `runId`）。
3. `index.html` 解析参数，请求 `GET /api/runs/:id`。
4. 根据 `target.kind` 打开 OP 或 Workflow 执行详情视图。
5. 若带 `stepId`，按 `(stepId, activationSeq, retrySeq)` 选中对应执行记录；记录不匹配时回退该 step 最新记录，`stepId` 本身不存在时按异常流程处理。

**异常流程**

- `runId` 不存在：提示“运行记录不存在”，回到运行历史列表。
- `stepId` 存在但 `activationSeq/retrySeq` 不匹配：该 Run 详情正常打开，选中该 step 的最新记录。
- `stepId` 不存在：该 Run 详情正常打开，选中该 Run 的默认（最新）记录。
- 参数缺失/非法：忽略深链，按普通进入方式展示运行历史列表。

**后置条件**

- URL 保留查询参数，刷新可复现同一视图。
- 在 Workflow 画布点击 OP 节点、或在节点详情切换“第 N 次执行”时，地址栏参数同步更新为当前 `runId/stepId/activationSeq/retrySeq`，刷新后仍定位到该节点与记录。
- 运行历史页（`index.html`）名称列同样为超链接：`href=index.html?runId=<runId>`，左键当前窗口、右键可新窗口；OP 进入后默认选中最新 step。

---

## 8. UC-06 Job 删除后查看历史

**前置条件**

- 某 Job 已产生历史运行，且 `job_runs.job_name` 已写入快照。

**主流程**

1. 用户删除该 Job。
2. 用户打开 Workflow 或 OP 管理页，展开对应对象，切到“执行历史”。
3. 后端返回该 Run 的 `jobName` 与 `jobKind` 快照。
4. 页面继续显示原 Job 名，不显示“已删除”。

**异常流程**

- 历史数据 `job_name` 为空：`jobKind=virtual` 显示“单次执行”；`jobKind=persistent` 的异常空快照显示 `—`；单次 OP/Workflow 新数据及已回填老数据为对象名称。

---

## 9. UC-07 存量库升级

**前置条件**

- 数据库为旧版本，`job_runs` 无 `job_name` 列。

**主流程**

1. 服务启动，执行 `schema.sql`（建缺失索引）。
2. 执行 `ensure_column(job_runs.job_name)` 补列。
3. 执行回填 SQL：持久运行优先取当前 Job 名，其次取 `job_runs.name`；单次 OP/Workflow 的虚拟运行取对象名称；均只回填 `NULL` 或空字符串。
4. 启动完成，历史接口可返回 `jobName` 与 `jobKind`。

**异常流程**

- 回填失败：记录告警，服务继续启动；接口返回 `jobName=null`，前端按 `jobKind` 规则降级展示；单次 OP/Workflow 历史在回填成功时显示对象名称。
- 重复启动：回填仅处理 `job_name IS NULL` 或空字符串的行，幂等。

---

## 10. UC-08 历史加载失败与重试

**主流程**

1. 用户切到“执行历史”，请求失败或返回 5xx。
2. 组件在历史区显示错误信息与“重试”按钮，详情区不受影响。
3. 用户点击“重试”，组件重新请求当前页。
4. 成功则渲染数据；失败则保持错误态。

**异常流程**

- 连续快速切标签：组件只渲染最后一次请求的结果，避免旧响应覆盖新视图。

---

## 11. UC-11 查看 OP 执行详情

**前置条件**

- 用户从运行历史、Workflow 画布节点或其他入口打开 OP 执行详情。
- 当前 Run 对该 step 至少有一条 StepRecord。

**主流程**

1. 标题展示 `执行详情: <targetname>(<run_name>)`，其中 `run_name` 取 `run.name`。
2. 标题同一行、标题后约 2 字符处展示执行历史下拉框。
3. 入参、正文默认折叠，只显示标题和 `▶` 图标。
4. 用户点击某个 `▶`，对应区块展开，图标变为 `▼`；再次点击恢复折叠，两个区块互不影响。
5. 用户切换执行历史下拉框中的“第 N 次执行”，两个区块重新折叠，内容更新为该次记录。
6. 输出区按内容渲染：不足 420 按实际高度，超过 420 容器内部滚动。

**异常流程**

- 详情没有对应 Run：标题括号内显示 `—`。
- Workflow 画布中的 OP 节点在本 Run 没有 StepRecord：节点置灰且不可点击，不进入 OP 执行详情。

**后置条件**

- 页面布局不因折叠或输出滚动产生横向溢出。

---

## 12. UC-12 查看执行详情开始与结束时间

**前置条件**

- 用户已打开 OP 执行详情或 Workflow 执行详情。

**主流程**

1. OP 执行详情在 `info-grid` 的“耗时”后展示“开始时间”“结束时间”，取当前选中 StepRecord 的 `startedAtMs`、`finishedAtMs`。
2. 用户切换“第 N 次执行”，两个时间同步切换为所选记录的起止时间。
3. Workflow 执行详情在 `info-grid` 的“耗时”后展示当前 Run 的开始时间、结束时间。
4. 时间统一按本地时区格式化为 `YYYY-MM-DD HH:mm:ss`。

**异常流程**

- 开始或结束时间为空、缺失或非法：对应字段显示 `—`。
- 运行中结束时间为空：显示 `—`，不显示“进行中”。

**后置条件**

- 时间字段不改变原有 `info-grid` 的网格布局；窄屏可自然换行。
