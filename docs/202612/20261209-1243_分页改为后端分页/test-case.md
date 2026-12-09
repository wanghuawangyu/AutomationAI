# 分页改为后端分页 - 测试用例

## 1. 测试范围与策略

### 1.1 范围

- 五个管理列表接口：`/api/clients`、`/api/ops`、`/api/workflows`、`/api/jobs`、`/api/runs`。
- 四个 options 接口：`/api/clients/options`、`/api/ops/options`、`/api/workflows/options`、`/api/jobs/options`。
- 数据层：过滤、`COUNT(*)`、`LIMIT/OFFSET`、稳定排序、派生字段批量计算、索引。
- 前端：五个管理页面、Workflow 编辑器、Runs 自动刷新、下拉框、深链。
- CLI：`client/op/workflow/job/runs list`、快照、名称解析、JSON 输出。
- 回归：执行历史三个 tab、既有 UI 分组测试、Rust 单元测试、接口文档。

### 1.2 策略

- 后端接口用集成测试或直接 HTTP 测试，覆盖默认值、边界、非法参数、筛选后分页。
- 数据层用 rusqlite 内存库或临时库，构造固定数据集，断言 SQL 结果与执行计划。
- 前端用 Playwright，断言请求 URL、响应处理、DOM 行数、刷新状态、旧响应丢弃。
- CLI 用集成测试或临时服务，断言请求参数、快照文件、终端输出。
- 性能用 `EXPLAIN QUERY PLAN` 与 1000 条页响应检查，不引入压测框架。

## 2. 测试环境与数据

### 2.1 环境

- 本地 Windows 运行环境，使用项目现有 Rust 工具链与 Python/Playwright 测试环境。
- 数据库：临时 SQLite 文件或内存库，启用 `PRAGMA foreign_keys = ON`、`journal_mode = WAL`。
- 后端与前端同版本启动；CLI 指向同一后端。

### 2.2 基础数据集

| 数据 | 数量 | 说明 |
| --- | --- | --- |
| Client | 25 条 | 15 条 `type=python`，10 条 `type=bash`；名称含 `alpha` / `beta` |
| OP | 1205 条 | 用于 options 1000 上限与 OP 库翻页；前 1000 条名称含 `op_` |
| Workflow | 12 条 | 其中 4 条 `needsUpdate=true` |
| Job | 30 条 | 10 条最近一次 Run 为 `failed`，5 条为 `cancelled`，15 条为 `success`；3 条 target 已删除 |
| Run | 120 条 | 覆盖 7 种状态、5 种 `triggeredBy`、op/workflow、persistent/virtual |
| StepRecord | 每条失败 Run 1~2 条失败步骤 | 用于 `failedStep` 与 `canRetry` |

### 2.3 固定时间基准

- 使用测试注入的 `now_ms` 或可控时钟；若无法注入，测试数据的时间戳相对当前时间生成，避免 `timeRange` 用例漂移。
- `timeRange` 用例固定 `startedAtMs`：1 小时内、25 小时前、3 天前、31 天前。

## 3. 后端接口用例

### TC-API-001 默认分页

- 前置：25 条 Client。
- 步骤：`GET /api/clients`。
- 期望：`page=1`、`pageSize=10`、`items.length=10`、`total=25`；响应键为 `items/total/page/pageSize`。
- 关联：AC-01、AC-06。

### TC-API-002 第二页

- 前置：25 条 Client。
- 步骤：`GET /api/clients?page=2&pageSize=10`。
- 期望：`items.length=10`、`total=25`、`page=2`、`pageSize=10`；第一页与第二页 `clientId` 无交集。
- 关联：AC-01、AC-06。

### TC-API-003 筛选后分页

- 前置：30 条 Client，15 条 `type=python`。
- 步骤：`GET /api/clients?type=python&page=2&pageSize=10`。
- 期望：`items.length=5`、`total=15`、`page=2`、`pageSize=10`；所有项 `type=python`。
- 关联：AC-02。

### TC-API-004 非法分页参数

- 步骤：分别请求：
  - `page=0`
  - `pageSize=0`
  - `pageSize=1001`
  - `page=abc`
  - `pageSize=-1`
- 期望：全部 `400`，`error.code=VALIDATION_ERROR`；错误信息指出具体参数。
- 关联：AC-03。

### TC-API-005 页码越界

- 前置：25 条 Client。
- 步骤：`GET /api/clients?page=99&pageSize=10`。
- 期望：`200`、`items=[]`、`total=25`、`page=99`、`pageSize=10`。
- 关联：AC-04。

### TC-API-006 只认 pageSize

- 前置：25 条 Client。
- 步骤：`GET /api/clients?page=2&page_size=5`。
- 期望：`pageSize=10` 为默认值，`page=2`；响应不出现 `page_size`。再用 `pageSize=5` 验证生效。
- 关联：AC-05。

### TC-API-007 响应结构

- 步骤：请求五个管理列表各一次。
- 期望：每个响应只含 `items/total/page/pageSize`；不含 `page_size`；`items` 为数组，`total` 为数字。
- 关联：AC-05、AC-06。

### TC-API-008 OP 列表字段裁剪

- 前置：OP 含 `content`、`workspace`、`inputs`、`outputs`。
- 步骤：`GET /api/ops?page=1&pageSize=10`。
- 期望：列表项不含 `content/workspace/inputs/outputs`；含 `opId/name/type/description/version/timeoutSeconds/updatedAtMs`。
- 关联：AC-06。

### TC-API-009 Workflow needsUpdate 过滤

- 前置：12 条 Workflow，4 条 `needsUpdate=true`。
- 步骤：
  - `GET /api/workflows?needsUpdate=true&page=1&pageSize=10`
  - `GET /api/workflows?needsUpdate=false&page=1&pageSize=10`
  - `GET /api/workflows?needsUpdate=maybe`
- 期望：true 返回 4 条且 `total=4`；false 返回 8 条且 `total=8`；非法值 400。
- 关联：AC-02、AC-03。

### TC-API-010 Job lastFailed 过滤

- 前置：30 条 Job；最新 Run 状态为 `failed` 10 条、`cancelled` 5 条、`success` 15 条。
- 步骤：`GET /api/jobs?lastFailed=true&page=1&pageSize=10`。
- 期望：返回 15 条（10 failed + 5 cancelled），`total=15`；每项 `lastRun.status` 为 `failed` 或 `cancelled`。
- 关联：AC-02。

### TC-API-011 Job 派生字段

- 前置：包含正常 target、已删除 target、无 Run 的 Job。
- 步骤：`GET /api/jobs?page=1&pageSize=30`。
- 期望：
  - 正常 target 的 `targetName` 为 OP/Workflow 名称。
  - 已删除 target 的 `targetName="(已删除)"`，`needsUpdate=true`。
  - 无 Run 的 `lastRun=null`。
  - 有 Run 的 `lastRun` 只含 `runId/status/startedAtMs/finishedAtMs/durationMs`。
- 关联：AC-02、AC-06。

### TC-API-012 Runs 筛选组合

- 前置：Runs 覆盖状态、targetKind、jobKind、triggeredBy、workspace、version。
- 步骤：分别请求：
  - `status=failed`
  - `targetKind=workflow`
  - `jobKind=virtual`
  - `triggeredBy=retry`
  - `workspace=/tmp/ws`
  - `version=3`
  - `keyword=build`
- 期望：每个条件只返回匹配项；组合条件为 AND；`total` 为过滤后总数。
- 关联：AC-02。

### TC-API-013 Runs version 对虚拟 Run

- 前置：存在 `jobVersion=null` 的 virtual Run。
- 步骤：`GET /api/runs?version=3`。
- 期望：virtual Run 不出现在结果中；`total` 不包含它。
- 关联：AC-02。

### TC-API-014 Runs timeRange

- 前置：`startedAtMs` 分别为 1 小时内、25 小时前、3 天前、31 天前；另有一条 `startedAtMs=null`。
- 步骤：分别请求 `timeRange=last_1h/last_24h/last_3d/last_30d`。
- 期望：
  - `last_1h` 只含 1 小时内。
  - `last_24h` 不含 25 小时前。
  - `last_3d` 含 3 天前。
  - `last_30d` 不含 31 天前。
  - `startedAtMs=null` 不匹配任何档。
- 关联：AC-02。

### TC-API-015 Runs 列表不返回 steps

- 前置：失败 Workflow Run 含失败 step。
- 步骤：`GET /api/runs?page=1&pageSize=10`。
- 期望：
  - 列表项不含 `steps`。
  - 失败项含 `failedStep {stepId,opName}`。
  - 成功项 `failedStep=null`。
  - 失败项 `canRetry` 按规则为 true/false，且含 `canRetryReason`。
- 关联：AC-06、设计 5.6。

### TC-API-016 options 字段与默认

- 步骤：分别请求四个 options 接口。
- 期望：
  - 默认 `page=1`、`pageSize=1000`。
  - Client 只含 `clientId/name/type`。
  - OP 只含 `opId/name/type/version`。
  - Workflow 只含 `workflowId/name/version/needsUpdate`。
  - Job 只含 `jobId/name/version/enabled/targetKind`。
  - 均不含描述、脚本、`inputs/outputs`、`lastRun`。
- 关联：AC-17。

### TC-API-017 options 路由优先级

- 步骤：`GET /api/clients/options`、`GET /api/ops/options` 等。
- 期望：返回 options 结构，不被 `/:id` 详情路由捕获；不返回 404 `CLIENT_NOT_FOUND`。
- 关联：AC-17。

### TC-API-018 稳定排序

- 前置：构造 20 条 `created_at_ms` 相同的 Client。
- 步骤：`page=1&pageSize=10` 与 `page=2&pageSize=10`。
- 期望：两页 `clientId` 无重复、无遗漏；合并后等于全量 20 条。
- 关联：AC-01、AC-06。

### TC-API-019 空筛选与空字符串

- 步骤：`GET /api/clients?keyword=&type=&page=1&pageSize=10`。
- 期望：空字符串等价于不过滤；`total` 等于全量；不报 400。
- 关联：AC-02。

### TC-API-020 错误响应不泄漏

- 步骤：触发非法参数与不存在详情。
- 期望：错误体只有 `{error:{code,message}}`；不含 SQL、路径、堆栈；列表 500 不暴露数据库错误文本。
- 关联：AC-03、AC-25。

## 4. 数据层用例

### TC-REPO-001 Client keyword 口径

- 前置：Client 名称含 `Alpha`，`binaryPath` 含 `/usr/bin/python`。
- 步骤：分别以 `alpha`、`PYTHON`、`/usr/bin` 查询。
- 期望：均能命中；大小写不敏感；覆盖名称、类型、二进制路径。
- 关联：AC-02。

### TC-REPO-002 OP keyword 口径

- 前置：OP 名称 `build`、描述含 `compile`、类型 `bash`。
- 步骤：分别以 `build`、`COMPILE`、`bash` 查询。
- 期望：均能命中；覆盖名称、类型、描述。
- 关联：AC-02。

### TC-REPO-003 Workflow needsUpdate SQL

- 前置：一个 Workflow 的节点引用 OP 旧版本；一个节点引用不存在 OP；一个全部最新。
- 步骤：调用 `list_workflows_page`，分别 `needsUpdate=true/false`。
- 期望：前两个为 true，第三个为 false；`total` 与过滤结果一致。
- 关联：AC-02。

### TC-REPO-004 Job targetName / needsUpdate

- 前置：Job target 为 op、workflow、已删除 op、已删除 workflow。
- 步骤：调用 `list_jobs_page`。
- 期望：
  - 正常 target 名称正确。
  - 已删除 target `targetName="(已删除)"`、`needsUpdate=true`。
  - Workflow 版本不一致或节点过期 → `needsUpdate=true`。
- 关联：AC-02。

### TC-REPO-005 Job lastFailed 取最新 Run

- 前置：同一 Job 最近三次 Run 状态依次 `failed`（最新）、`success`、`failed`（更早）。
- 步骤：`lastFailed=true`。
- 期望：命中；判定基于最新 Run，不是历史任意失败。
- 关联：AC-02。

### TC-REPO-006 lastRun 批量查询

- 前置：一页 10 个 Job，每个有不同最近 Run。
- 步骤：调用 `list_jobs_page` 与 `last_runs_by_ids`。
- 期望：只执行一次批量查询；10 个 Job 的 `lastRun` 与逐个查询结果一致；无 N+1。
- 关联：AC-06、性能。

### TC-REPO-007 RunFilter 矩阵

- 步骤：对 `RunFilter` 的每个字段单独与组合过滤。
- 期望：与接口用例 TC-API-012/013/014 一致；`from_query` 与 `from_json` 生成同一 WHERE 语义。
- 关联：AC-02、AC-24。

### TC-REPO-008 failedStep 批量

- 前置：一页 10 个 Run，3 个有失败步骤，其中 1 个有两条失败步骤。
- 步骤：调用 `failed_steps_by_run_ids`。
- 期望：每个 Run 只返回最后一条失败/超时步骤；无失败的 Run 不在 map 中；只执行一次查询。
- 关联：AC-06。

### TC-REPO-009 COUNT 与分页同事务

- 步骤：代码审查 + 并发测试：在 COUNT 后、SELECT 前插入一条匹配数据。
- 期望：由于同一读事务，`total` 与 `items` 基于同一快照；不出现 `total=26` 但两页合计 25 的错位。
- 关联：AC-01、AC-06。

### TC-REPO-010 索引执行计划

- 步骤：对五个列表分页 SQL 执行 `EXPLAIN QUERY PLAN`。
- 期望：使用 `idx_*_created`、`idx_runs_job_created`、`idx_runs_list_order`、`idx_steps_run_status`；不出现大表 `SCAN`。
- 关联：AC-25、性能。

### TC-REPO-011 retry_context_by_ids 批量

- 前置：当前页 10 个 Run，涉及 3 个 Workflow、5 个 Job，其中 1 个 Workflow 不存在、1 个 Job `needsUpdate=true`。
- 步骤：调用 `retry_context_by_ids`。
- 期望：只执行一次 Workflow 查询和一次 Job 查询；返回两个 map；不存在的 ID 不在 map；`canRetry` 判定使用该 map，不逐条查询。
- 关联：设计 5.6、性能。

## 5. 前端用例

### TC-UI-001 Client 列表请求与渲染

- 前置：25 条 Client；打开 `client.html`。
- 步骤：等待首屏；断言请求 URL；点击下一页。
- 期望：
  - 首屏请求含 `page=1&pageSize=10`。
  - DOM 行数为 10。
  - 下一页请求含 `page=2&pageSize=10`。
  - 分页条显示总数 25。
- 关联：AC-01、AC-06、AC-07。

### TC-UI-002 搜索重置页码

- 前置：当前 `page=2`。
- 步骤：在搜索框输入关键词，等待防抖。
- 期望：请求含 `page=1`、`pageSize=10`、`keyword=...`；不保留 `page=2`。
- 关联：AC-07、AC-10。

### TC-UI-003 pageSize 保持

- 前置：Client 列表。
- 步骤：选择 `pageSize=50`；翻到第 2 页；再输入关键词。
- 期望：
  - 翻页请求含 `page=2&pageSize=50`。
  - 搜索请求含 `page=1&pageSize=50`。
  - 控件仍显示 50。
- 关联：AC-08。

### TC-UI-004 刷新恢复初始

- 前置：Client 列表处于 `page=3&pageSize=50` 且有筛选。
- 步骤：刷新页面。
- 期望：新请求 `page=1&pageSize=10`，筛选为空；DOM 显示第 1 页。
- 关联：AC-09。

### TC-UI-005 删除最后一条回退

- 前置：第 2 页只有 1 条。
- 步骤：删除该条。
- 期望：删除后请求第 1 页；不显示空页；`total` 减 1。
- 关联：AC-11。

### TC-UI-006 OP 列表与详情

- 前置：OP 列表当前页 10 条。
- 步骤：打开列表；点击某行详情。
- 期望：
  - 列表请求带分页；行数 10。
  - 列表响应不含 `inputs/outputs` 时页面不报错。
  - 点击详情后请求 `/api/ops/{id}`，展示入参/出参/脚本。
- 关联：AC-06。

### TC-UI-007 Workflow 筛选

- 前置：12 条 Workflow，4 条需更新。
- 步骤：选择“需更新”筛选。
- 期望：请求含 `needsUpdate=true&page=1&pageSize=10`；只渲染 4 条。
- 关联：AC-02、AC-07。

### TC-UI-008 Job 列表派生字段

- 前置：Job 列表含正常/已删除 target、无 Run/有 Run。
- 步骤：打开 `job.html`。
- 期望：`targetName`、`needsUpdate`、`lastRun` 来自当前页响应；不请求全量 OP/Workflow/Run 列表。
- 关联：AC-06、AC-07。

### TC-UI-009 Runs 筛选请求

- 前置：Runs 页。
- 步骤：设置 `status=failed`、`pageSize=50`、翻到第 2 页。
- 期望：请求含 `page=2&pageSize=50&status=failed`；DOM 行数不超过 50。
- 关联：AC-07、AC-08。

### TC-UI-010 Runs 自动刷新保持状态

- 前置：`page=3`、`pageSize=50`、`status=failed`，自动刷新开启。
- 步骤：等待一次自动刷新。
- 期望：请求为 `page=3&pageSize=50&status=failed`；页码仍 3；筛选控件未清空。
- 关联：AC-12、AC-13。

### TC-UI-011 Runs 当前页收敛

- 前置：`page=3`，总页数原为 3；删除数据使总页数变 2。
- 步骤：触发刷新。
- 期望：先请求 `page=3`，返回空；随后请求 `page=2`；页码显示 2；只重试一次。
- 关联：AC-14。

### TC-UI-012 旧刷新响应丢弃

- 前置：用 Playwright 拦截 `/api/runs`，让请求 A 延迟 2s。
- 步骤：触发 A；修改筛选触发 B；让 B 先返回；A 后返回。
- 期望：页面保持 B 的结果；A 不覆盖；无重复渲染。
- 关联：AC-15。

### TC-UI-013 Run ID 不变只更新行内

- 前置：当前页 Run ID 列表不变。
- 步骤：触发刷新，令状态字段变化。
- 期望：`lastListStructure` 不变；只更新行内状态/时长，不重建整表；无闪烁。
- 关联：AC-16。

### TC-UI-014 OP 库 1000 条与搜索

- 前置：1205 条 OP。
- 步骤：打开 Workflow 编辑器；输入关键词；翻到第 2 页。
- 期望：
  - 首次请求 `page=1&pageSize=1000`。
  - 响应只含轻量字段。
  - 搜索请求带 `keyword` 且 `page=1`。
  - 翻页请求 `page=2&pageSize=1000`。
- 关联：AC-17、AC-18。

### TC-UI-015 拖拽创建拉详情

- 前置：OP 库当前页有 OP，但列表项无 `inputs`。
- 步骤：拖拽到画布。
- 期望：
  - drop 后请求 `/api/ops/{opId}`。
  - 节点按详情 `inputs` 生成 `bindings`。
  - 节点标题、版本、超时正确。
- 关联：AC-19。

### TC-UI-016 打开编辑器预取详情

- 前置：Workflow 引用 3 个不同 OP，其中 1 个不在当前 OP 库页。
- 步骤：打开编辑器。
- 期望：对 3 个 `opId` 去重请求详情；节点标题/入参/出参完整；不依赖当前 OP 库页。
- 关联：AC-20。

### TC-UI-017 下拉框 options

- 前置：Job 编辑页。
- 步骤：打开 OP/Client/Workflow 下拉框。
- 期望：请求对应 `/options?page=1&pageSize=1000`；不请求 `/api/ops` 等管理列表全量；选项正确。
- 关联：AC-17。

### TC-UI-018 深链 Run 详情

- 前置：存在 Run ID。
- 步骤：打开 `index.html?runId={id}`。
- 期望：请求 `/api/runs/{id}` 打开详情；不扫描全量 `RUNS`；返回列表时 `page=1&pageSize=10`、筛选为空。
- 关联：AC-09、AC-06。

### TC-UI-019 请求失败态

- 前置：拦截列表请求返回 500。
- 步骤：打开列表或翻页。
- 期望：显示错误态与重试；不显示空列表；旧数据保留（如有）。
- 关联：AC-07、AC-25。

### TC-UI-020 Runs 导出条数

- 前置：Runs 页筛选后 `total=12`。
- 步骤：打开导出弹窗；执行导出。
- 期望：弹窗显示 12 条 Run；不请求全量 Runs 计算明细；导出后文件名/提示使用后端 `count/detailCount`。
- 关联：AC-24。

### TC-UI-021 Job 表单选择 OP 拉详情

- 前置：Job 页选项来自 `/api/ops/options`，列表项不含 `inputs`。
- 步骤：新建 Job，选择 target 类型 OP，再选择一个 OP。
- 期望：选择后请求 `/api/ops/{opId}`；入参表按详情 `inputs` 渲染；`collectJobForm` 的 `opId/opVersion` 正确。
- 关联：设计 6.2、6.6。

### TC-UI-022 options 带 query 缓存 refill

- 前置：`api.js` 中 options 缓存为空。
- 步骤：请求 `/api/ops/options?page=1&pageSize=1000&keyword=build`。
- 期望：`__refreshCache` 先剥掉 query，再识别 `/api/ops/options` 并 refill；缓存含返回项，不把 `ops/options?page=...` 当路径。
- 关联：设计 6.3。

## 6. CLI 用例

### TC-CLI-001 client list 请求参数

- 步骤：`client list --keyword alpha --page 2 --page-size 20`。
- 期望：后端收到 `page=2&pageSize=20&keyword=alpha`；不再无参数拉全量。
- 关联：AC-21。

### TC-CLI-002 runs list 筛选

- 步骤：`runs list --status failed --page 1 --page-size 50`。
- 期望：请求带 `status=failed&page=1&pageSize=50`；终端只显示 50 条以内。
- 关联：AC-21。

### TC-CLI-003 快照循环拉取

- 前置：匹配数据 2500 条。
- 步骤：执行 `client list --keyword foo --page 1 --page-size 10`。
- 期望：按 1000/页请求第 1、2、3 页；快照包含 2500 条；终端只显示第 1 页 10 条。
- 关联：AC-21、AC-22。

### TC-CLI-004 快照 total 不一致

- 前置：模拟接口 `total=2500`，但累计只返回 2400 条。
- 步骤：执行列表。
- 期望：报“快照条数与 total 不一致”；不保存新快照；保留旧快照。
- 关联：AC-22。

### TC-CLI-005 快照序号稳定

- 前置：快照 25 条，按筛选结果排序。
- 步骤：`client show 11`；再以相同筛选重新生成快照；`client show 11`。
- 期望：两次解析到同一 `clientId`；序号基于筛选结果。
- 关联：AC-22。

### TC-CLI-006 快照优先解析

- 步骤：输入快照中存在的名称。
- 期望：直接返回快照项，不请求 options。
- 关联：AC-21。

### TC-CLI-007 options 解析

- 前置：名称不在快照中，但在 options 中。
- 步骤：输入该名称。
- 期望：请求 `/options?keyword=...&pageSize=1000`，精确匹配后返回；不回退全量列表。
- 关联：AC-21。

### TC-CLI-008 名称歧义

- 前置：options 中有两个同名项（构造测试数据）。
- 步骤：输入该名称。
- 期望：报 `ENTITY_AMBIGUOUS`，提示使用 ID；不随机选择。
- 关联：AC-21。

### TC-CLI-009 JSON 输出字段

- 步骤：`client list --format json`。
- 期望：含 `page`、`pageSize`、`total`；不含 `page_size`；列表项序号正确。
- 关联：AC-05、AC-21。

### TC-CLI-010 无页码只展示第 1 页

- 前置：匹配数据 25 条。
- 步骤：`client list --keyword foo`（不带 `--page`）。
- 期望：终端只输出第 1 页默认 10 条；快照仍包含 25 条；请求走分页快照，不是无参数全量接口。
- 补充：`runs list` 不带 `--page` 时只输出第 1 页默认 20 条；`--all` 才输出全部。
- 关联：AC-21、AC-22。

## 7. 回归用例

### TC-REG-001 执行历史三分页

- 步骤：分别请求 Job/Workflow/OP Runs 三个接口，默认不传分页；再传 `page=2&pageSize=5`。
- 期望：默认 `page=1`、`pageSize=5`；响应结构不变；上限 100；与改造前一致。
- 关联：AC-23。

### TC-REG-002 UI 分组测试

- 步骤：按既有 UI 分组执行全部用例。
- 期望：分组全部通过；无因全量列表假设导致的失败。
- 关联：AC-25、AC-26。

### TC-REG-003 Rust 单元测试

- 步骤：`cargo test`。
- 期望：全部通过；`list_json` 旧断言已改为分页断言；新增分页/过滤测试通过。
- 关联：AC-25。

### TC-REG-004 CLI 集成测试

- 步骤：执行现有 CLI 集成测试。
- 期望：全部通过；涉及全量列表的辅助函数改为 `pageSize=1000` 或逐页聚合。
- 关联：AC-25、AC-26。

### TC-REG-005 文档字段

- 步骤：全仓库搜索 `page_size`。
- 期望：接口文档、CLI 文档、测试说明中不再残留 `page_size` 作为有效参数；历史兼容说明除外。
- 关联：AC-27。

### TC-REG-006 导出与列表一致

- 步骤：设置一组筛选，记录列表 `total`；导出后比对 `count`；逐条比对导出 runId 与列表逐页聚合的 runId。
- 期望：`count=total`；runId 集合一致；顺序一致。
- 关联：AC-24。

## 8. 性能与容量用例

### TC-PERF-001 Client/OP/Workflow/Job 索引

- 步骤：对四个列表分页 SQL 执行 `EXPLAIN QUERY PLAN`。
- 期望：使用 `idx_*_created`；无大表全扫描；排序不产生临时 B-tree（或可接受）。
- 关联：AC-25。

### TC-PERF-002 Job 最近运行索引

- 步骤：对 Job 的 `last_status/last_run_id` 子查询执行 `EXPLAIN QUERY PLAN`。
- 期望：使用 `idx_runs_job_created`；不扫描全部 `job_runs`。
- 关联：AC-25。

### TC-PERF-003 Runs 失败步骤索引

- 步骤：对 `failed_steps_by_run_ids` 执行 `EXPLAIN QUERY PLAN`。
- 期望：使用 `idx_steps_run_status`；只扫描当前页 Run 的步骤。
- 关联：AC-25。

### TC-PERF-004 1000 条 options 响应

- 前置：1205 条 OP。
- 步骤：请求 `/api/ops/options?pageSize=1000`。
- 期望：响应只含 4 个字段；无 `content/inputs/outputs/description`；响应体大小在合理范围；`total=1205`。
- 关联：AC-17、AC-18。

## 9. AC 覆盖矩阵

| 验收 | 对应用例 |
| --- | --- |
| AC-01 | TC-API-001、TC-API-002、TC-API-018、TC-UI-001 |
| AC-02 | TC-API-003、TC-API-009、TC-API-010、TC-API-012、TC-API-013、TC-API-014、TC-API-019、TC-REPO-001~005、TC-UI-007 |
| AC-03 | TC-API-004、TC-API-009、TC-API-020 |
| AC-04 | TC-API-005 |
| AC-05 | TC-API-006、TC-API-007、TC-CLI-009 |
| AC-06 | TC-API-001、TC-API-002、TC-API-008、TC-API-015、TC-UI-001、TC-UI-006、TC-UI-008、TC-UI-018 |
| AC-07 | TC-UI-001、TC-UI-002、TC-UI-007、TC-UI-008、TC-UI-009、TC-UI-019 |
| AC-08 | TC-UI-003、TC-UI-009 |
| AC-09 | TC-UI-004、TC-UI-018 |
| AC-10 | TC-UI-002 |
| AC-11 | TC-UI-005 |
| AC-12 | TC-UI-010 |
| AC-13 | TC-UI-010 |
| AC-14 | TC-UI-011 |
| AC-15 | TC-UI-012 |
| AC-16 | TC-UI-013 |
| AC-17 | TC-API-016、TC-API-017、TC-UI-014、TC-UI-017、TC-PERF-004 |
| AC-18 | TC-UI-014、TC-PERF-004 |
| AC-19 | TC-UI-015 |
| AC-20 | TC-UI-016 |
| AC-21 | TC-CLI-001、TC-CLI-002、TC-CLI-006、TC-CLI-007、TC-CLI-008、TC-CLI-009、TC-CLI-010 |
| AC-22 | TC-CLI-003、TC-CLI-004、TC-CLI-005、TC-CLI-010 |
| AC-23 | TC-REG-001 |
| AC-24 | TC-REPO-007、TC-UI-020、TC-REG-006 |
| AC-25 | TC-REG-002、TC-REG-003、TC-REG-004、TC-PERF-001~003、TC-API-020 |
| AC-26 | TC-REG-002、TC-REG-004 |
| AC-27 | TC-REG-005 |

## 10. 执行顺序与通过标准

### 10.1 执行顺序

1. 数据层：TC-REPO-001~011。
2. 后端接口：TC-API-001~020。
3. CLI：TC-CLI-001~010。
4. 前端：TC-UI-001~022，按页面分组执行。
5. 回归：TC-REG-001~006。
6. 性能：TC-PERF-001~004。

### 10.2 通过标准

- 所有 AC 至少被一个用例覆盖，矩阵无空行。
- 后端、CLI、前端用例全部通过；失败用例有明确记录和修复结论。
- `cargo test` 全部通过；UI 分组测试全部通过。
- `EXPLAIN QUERY PLAN` 无大表全扫描。
- 文档中 `page_size` 不再作为有效参数出现。
- 执行历史三个 tab 的接口、默认值和响应结构与改造前一致。
