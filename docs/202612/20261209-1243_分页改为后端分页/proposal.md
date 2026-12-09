# 分页改为后端分页

## 1. 需求信息

| 项目 | 内容 |
| --- | --- |
| 需求目录 | `20261209-1243_分页改为后端分页` |
| 创建时间 | 2026-12-09 12:43（UTC+8） |
| 状态 | 已实现，全量回归与审核通过 |
| 影响端 | 后端 API、管理页面、Workflow 编辑器、CLI、测试与文档 |

## 2. 背景与问题

当前 Client、OP、Workflow、Job、Runs 五个管理列表虽然接口带有分页语义，但实际仍是前端分页：

- 页面首次加载请求列表接口时不带分页参数，后端返回全部匹配数据。
- 前端把全量数据存入 `allXxx` / `fetchedXxx`，再在本地做筛选、搜索和 `slice`。
- 接口即使收到 `page` / `pageSize`，也没有真正限制返回条数。
- 数据量增大后，单次响应体、前端内存和渲染成本都会随总量线性增长。

执行历史的三个 tab（Job Runs、Workflow Runs、OP Runs）已经由后端使用 `COUNT(*)` + `LIMIT/OFFSET` 实现分页，本次保持不变。

## 3. 目标

1. 五个管理列表改为真正的后端分页：后端先过滤，再取当前页，只返回当前页数据。
2. 搜索和筛选全部下沉到后端，前端不再对全量数组做本地过滤。
3. 统一分页契约，默认 `page=1`、`pageSize=10`，不再返回无界全量数据。
4. 新增轻量 options 接口，供下拉框、引用选择、名称解析和 Workflow 编辑器 OP 库使用。
5. Workflow 编辑器 OP 库按 1000 条/页查询，搜索走服务端，不返回 OP 正文和入出参。
6. Runs 页面自动刷新保持当前页码、当前 `pageSize` 和当前筛选条件，不回到第 1 页。
7. 每个列表的 `pageSize` 在页面未卸载期间保持；刷新或重新打开页面时恢复初始值。

## 4. 非目标

- 不改造执行历史三个 tab 的分页实现。
- 不把 Runs 导出改为分页导出；导出仍是按筛选条件导全量。
- 不引入游标分页、虚拟滚动或前端构建链。
- 不做跨页面持久化，不使用 `localStorage`、`sessionStorage` 或 URL 参数恢复筛选和分页状态。
- 不改变现有权限模型和接口鉴权方式。

## 5. 统一分页契约

### 5.1 请求参数

五个管理列表和四个 options 接口统一使用：

| 参数 | 类型 | 默认值 | 约束 |
| --- | --- | --- | --- |
| `page` | 整数 | `1` | 必须 ≥ 1 |
| `pageSize` | 整数 | 管理列表 `10`，options `1000` | `1 ~ 1000` |

约定：

- 只接受 `pageSize`，不再接受或返回 `page_size`。
- 旧调用方必须同步改为 `pageSize`，不保留兼容别名。
- 非法 `page` / `pageSize` 返回 `400 VALIDATION_ERROR`。
- 页码超过最后一页返回 `200` 和空 `items`，`total` 保持过滤后的总数。
- 请求参数中的筛选条件全部参与 `total` 计算。

### 5.2 响应结构

```json
{
  "items": [],
  "total": 0,
  "page": 1,
  "pageSize": 10
}
```

- `total`：当前筛选条件下的总条数，不是当前页条数。
- `items`：当前页数据，长度不超过 `pageSize`。
- `page`、`pageSize`：回显本次生效值，便于前端和 CLI 校验。
- 不返回 `page_size` 同值字段。

### 5.3 排序与翻页稳定性

- 保持各列表现有业务排序。
- 排序字段必须追加唯一键作为兜底，例如 `created_at_ms DESC, id DESC`，避免翻页时重复或漏数据。
- `COUNT(*)` 与分页查询必须使用同一套筛选条件和同一个数据库连接；必要时放在同一读事务中，避免两次查询之间数据变化导致 `total` 与 `items` 不一致。

## 6. 筛选与搜索口径

| 列表 | 接口 | 查询参数 | 匹配口径 |
| --- | --- | --- | --- |
| Client | `GET /api/clients` | `keyword`、`type` | `keyword` 匹配名称、类型、二进制路径；`type` 精确匹配 |
| OP | `GET /api/ops` | `keyword` | 匹配名称、类型、描述 |
| Workflow | `GET /api/workflows` | `keyword`、`needsUpdate` | `keyword` 匹配名称、描述；`needsUpdate=true/false` |
| Job | `GET /api/jobs` | `keyword`、`needsUpdate`、`lastFailed` | `keyword` 匹配名称、Target 名称、描述；`lastFailed=true` 表示最近一次运行状态为 `failed` / `timeout` / `cancelled` |
| Runs | `GET /api/runs` | `status`、`targetKind`、`jobKind`、`triggeredBy`、`workspace`、`version`、`timeRange`、`keyword` | `keyword` 匹配 Run 名称、Target 名称；`version` 精确匹配 `jobVersion`；`timeRange` 按服务端当前时间计算 |

补充规则：

- `keyword` 统一不区分大小写，使用包含匹配。
- Runs 的 `timeRange` 取值保持 `last_1h`、`last_24h`、`last_2d`、`last_3d`、`last_5d`、`last_30d`。
- Runs 的虚拟 Run `jobVersion` 为空时，不匹配任何 `version` 条件。
- `needsUpdate`、`lastFailed` 必须在分页前完成过滤，不能先取一页再在前端判断。
- Runs 列表和 `POST /api/runs/export` 共用同一套过滤语义，避免页面与导出结果不一致。

## 7. 五个管理列表改造

### 7.1 通用页面行为

每个管理列表维护独立状态：

- `currentPage`
- `pageSize`
- `total`
- `items`
- 当前筛选条件

页面请求必须携带 `page`、`pageSize` 和全部筛选参数。前端不得再保存全量 `allXxx` / `fetchedXxx`，不得再调用 `slice` 做分页。

### 7.2 翻页与筛选

- 点击上一页、下一页：保持当前筛选条件和 `pageSize`，只改变 `page`。
- 修改搜索词或筛选条件：`page` 重置为 1，`pageSize` 保持不变。
- 修改 `pageSize`：`page` 重置为 1。
- 删除当前页最后一条后：刷新当前页；如果当前页为空且 `page > 1`，回退到上一页。
- 新增、编辑、删除成功后：刷新当前页，不重置筛选条件。
- 请求必须带序列号；旧请求返回时如果已不是最新请求，直接丢弃，避免覆盖用户刚改完的筛选结果。
- 加载中、空数据、请求失败要有明确状态，不能把失败静默当成空列表。

### 7.3 `pageSize` 保持规则

- 每个列表独立维护自己的 `pageSize`，初始值为 10。
- 用户选择 50、100、1000 后，后续翻页、搜索、筛选、增删改刷新都继续使用当前值。
- `pageSize` 不会因为筛选、刷新、自动刷新被重置回 10。
- 只有用户主动修改每页条数时，才把 `page` 重置为 1。
- 后端统一限制 `pageSize` 最大 1000。

### 7.4 页面重新打开与刷新

采用不持久化策略：

- 刷新浏览器、重新打开 HTML、重新进入管理页面，全部恢复初始状态：`page=1`、`pageSize=10`、所有筛选和搜索条件为空。
- 不用 `localStorage`、`sessionStorage` 或 URL 参数恢复上次状态。
- 只有当前页面没有卸载时的翻页、筛选、自动刷新，才保留当前状态。
- 深链直接打开某条 Run 详情不受影响；返回列表时仍按初始分页和空筛选处理。

## 8. Runs 页面自动刷新

Runs 页面的自动刷新和手动刷新必须遵循以下规则：

1. 从当前筛选控件读取 `status`、`targetKind`、`jobKind`、`triggeredBy`、`workspace`、`version`、`timeRange`、`keyword`。
2. 携带当前 `page` 和当前 `pageSize` 请求 `/api/runs?...`。
3. 刷新后保持当前页码、当前 `pageSize` 和当前筛选条件，不回到第 1 页，不清空筛选控件。
4. 如果刷新后总数变少、当前页已不存在，则收敛到最后一页并重新请求；不要直接回到第 1 页。
5. 自动刷新请求带序列号，旧响应不得覆盖新筛选条件下的结果。
6. 当前页 Run ID 列表未变化时，只做行内状态更新；ID 列表变化时再重绘表格，避免闪烁。
7. 手动刷新与自动刷新共用同一刷新函数和同一套参数构造逻辑。
8. 自动刷新不得重置 `lastListStructure`、`currentPage`、`pageSize` 或筛选控件。

## 9. 轻量 options 接口

新增：

- `GET /api/clients/options`
- `GET /api/ops/options`
- `GET /api/workflows/options`
- `GET /api/jobs/options`

统一支持 `page`、`pageSize`、`keyword`，并可按列表需要支持 `type`、`needsUpdate`、`enabled` 等筛选。

默认 `pageSize=1000`，上限 1000。响应结构同样为 `{ items, total, page, pageSize }`。

返回字段只保留选择所需：

| 接口 | 字段 |
| --- | --- |
| `/api/clients/options` | `clientId`、`name`、`type` |
| `/api/ops/options` | `opId`、`name`、`type`、`version` |
| `/api/workflows/options` | `workflowId`、`name`、`version`、`needsUpdate` |
| `/api/jobs/options` | `jobId`、`name`、`version`、`enabled`、`targetKind` |

options 接口不得返回描述、脚本、`inputs`、`outputs`、`lastRun` 等大字段。

## 10. Workflow 编辑器 OP 库

- OP 库数据源从全量 `OPS` 改为 `GET /api/ops/options`。
- 首次加载请求 `page=1&pageSize=1000`。
- 搜索框改为服务端 `keyword` 查询，输入防抖后重置到第 1 页。
- OP 库提供上一页 / 下一页和总数展示；每页固定 1000 条。
- 拖拽创建节点时，只使用轻量项中的 `opId`、`name`、`type`、`version`。
- 创建节点或打开节点配置时，按 `opId` 调 `GET /api/ops/{id}` 获取 `inputs`、`outputs`、`timeoutSeconds` 等详情。
- 已引用但不在当前 OP 库页的 OP，按唯一 `opId` 去重后拉取详情并缓存，不能依赖当前页数据。
- 节点详情、输出选择、绑定关系展示都从详情缓存读取，不再依赖全量 `OP_BY_ID`。

## 11. 其他下拉框与名称解析

Client、Workflow、Job 选择器以及 Run 名称解析统一改用 options 接口：

- 下拉框首次加载取 `pageSize=1000`。
- 支持输入关键词后走服务端 `keyword` 查询。
- 不再调用管理列表接口拿全量数据。
- 需要展示详情时，再按 ID 调对应详情接口。

## 12. CLI 影响

`client / op / workflow / job / runs list` 改为把 `page`、`pageSize` 和筛选参数传给后端，不再本地过滤全量。

CLI 快照规则：

- 为保留现有“序号基于筛选结果”的语义，生成快照时按每页 1000 条向后端逐页拉取，直到达到 `total`。
- 终端只展示目标页，不展示快照全量。
- 快照记录当前筛选条件、`total`、生成时间和条目顺序。
- 名称解析优先查快照；未命中时调用对应 options 接口的 `keyword` 查询，再做精确匹配。
- CLI 的列表 JSON 输出增加 `page`、`pageSize`、`total` 字段。
- CLI 默认每页条数保持现有行为，但不得超过 1000。

## 13. 后端实现约束

- 用统一的分页参数解析和校验替换 `src/util.rs` 中固定返回 `page:1`、`page_size:10` 的 `list_json`。
- 五个管理列表的 repo 查询改为“过滤条件 + `COUNT(*)` + `LIMIT/OFFSET`”，返回 `(items, total)`。
- 筛选条件必须抽成可复用的查询构造器，列表、options、Runs 导出共用，避免三套口径。
- `Job.lastRun`、`Run.canRetry`、`Workflow/Job.needsUpdate` 只对当前页数据计算；需要关联数据时按当前页 ID 批量查询，禁止逐条 N+1。
- `Job.lastFailed`、`Workflow/Job.needsUpdate` 如果依赖关联数据，必须在分页前通过 SQL 子查询或 JOIN 完成过滤。
- options 查询只 SELECT 必要字段，不读取大文本列。
- 评估并补充分页排序和关联查询所需索引；Runs 的 Job 最近运行查询至少需要覆盖 `job_runs(job_id, created_at_ms)` 的索引。
- 执行历史 `src/api/history.rs` 与 `src/repo/history.rs` 保持现有 `page/pageSize` 和响应结构，不改默认值。
- `POST /api/runs/export` 继续全量导出，但必须复用 Runs 列表的过滤语义。

## 14. 验收标准

### 14.1 接口分页

- AC-01：25 条 Client，请求 `page=2&pageSize=10`，返回 10 条，`total=25`，`page=2`，`pageSize=10`。
- AC-02：30 条 Client 中 15 条为某类型，请求 `type=...&page=2&pageSize=10`，返回 5 条，`total=15`。
- AC-03：`page=0`、`pageSize=0`、`pageSize=1001` 返回 400。
- AC-04：页码超过最后一页返回 200、空 `items`、`total` 不变。
- AC-05：响应中不再出现 `page_size`；请求只认 `pageSize`。
- AC-06：五个管理列表的响应体只包含当前页数据，不再返回全量。

### 14.2 页面行为

- AC-07：五个列表翻页、搜索、筛选时，请求均带 `page`、`pageSize` 和筛选参数，DOM 只渲染当前页。
- AC-08：`pageSize` 改为 50 后，翻到第 2 页仍使用 50；再筛选仍使用 50。
- AC-09：刷新页面或重新打开 HTML 后，恢复 `page=1`、`pageSize=10`、筛选为空。
- AC-10：修改筛选条件时 `page` 重置为 1，`pageSize` 不变。
- AC-11：删除当前页最后一条后，页面回退到上一页而不是显示空页。

### 14.3 Runs 自动刷新

- AC-12：在第 3 页、带筛选条件、`pageSize=50` 时触发自动刷新，请求仍为 `page=3&pageSize=50` 且筛选参数不变。
- AC-13：自动刷新后筛选控件不被清空，页码不回到第 1 页。
- AC-14：刷新后总数减少导致第 3 页不存在时，收敛到最后一页并请求该页。
- AC-15：旧刷新响应晚到时不覆盖新筛选结果。
- AC-16：当前页 Run ID 不变时只更新行内状态，不整表重绘。

### 14.4 options 与 Workflow 编辑器

- AC-17：`/api/ops/options?pageSize=1000` 只返回 `opId`、`name`、`type`、`version`，不返回 `inputs`、`outputs`、脚本和描述。
- AC-18：Workflow 编辑器 OP 库首次请求 `pageSize=1000`，搜索走服务端 `keyword`，翻页正常。
- AC-19：拖拽创建节点后能按 `opId` 拉到详情并正确生成 `inputs` 绑定。
- AC-20：已引用但不在当前 OP 库页的 OP，打开节点配置时仍能显示完整详情。

### 14.5 CLI 与兼容性

- AC-21：`runs list`、`client list`、`op list`、`workflow list`、`job list` 不再本地过滤全量，请求带分页参数。
- AC-22：CLI 快照序号仍基于筛选结果，翻页后序号稳定。
- AC-23：执行历史三个 tab 的接口、默认分页和响应结构保持不变。
- AC-24：Runs 导出仍为全量，结果与页面筛选口径一致。

### 14.6 回归

- AC-25：现有 UI 分组测试、CLI 集成测试、Rust 单元测试全部通过。
- AC-26：依赖全量列表的测试辅助函数改为 `pageSize=1000` 或逐页拉取，不再假设一次返回全部。
- AC-27：项目内接口文档同步改为 `pageSize`，删除 `page_size` 描述。

## 15. 测试与验证方式

- 后端：为五个列表分别增加分页、筛选后分页、非法参数、越界页、稳定排序测试。
- 数据层：用 `EXPLAIN QUERY PLAN` 或等价方式确认分页查询使用索引，不因 `COUNT(*)` 和 `LIMIT/OFFSET` 产生明显全表扫描。
- 页面：Playwright 断言请求 URL 带 `page`、`pageSize`、筛选参数，并断言 DOM 行数与当前页一致。
- Runs 刷新：用可控延迟模拟旧请求晚到，验证序列号丢弃逻辑；切换页码和筛选后等待自动刷新，断言状态不被重置。
- Workflow 编辑器：拦截 options 和 OP 详情请求，验证轻量字段、1000 条分页、关键词搜索和节点绑定。
- CLI：验证列表请求参数、快照序号、options 名称解析和分页输出。
- 回归：执行历史三个 tab 的现有测试保持通过；Runs 导出结果与列表筛选结果逐条比对。

## 16. 风险与应对

| 风险 | 影响 | 应对 |
| --- | --- | --- |
| 严格分页破坏旧调用 | CLI、测试、下拉框拿不到数据 | 一次性改造全部调用方；接口文档同步；不保留无界响应 |
| 筛选与分页顺序错误 | 只过滤当前页，`total` 和结果错误 | 统一查询构造器；先 WHERE 再 COUNT/LIMIT；用筛选后分页测试覆盖 |
| Job `lastFailed`、`needsUpdate` 子查询慢 | 列表响应变慢 | 分页前 SQL 过滤；补索引；用执行计划验证 |
| 当前页关联数据 N+1 | 每页多次查询 | 按当前页 ID 批量查询 `lastRun`、`canRetry`、版本引用 |
| Runs 自动刷新覆盖用户操作 | 筛选被清空或页码跳回 | 请求序列号；刷新参数从当前控件读取；不重建筛选控件 |
| 页码漂移 | 新数据插入后同一页码内容变化 | 保留页码是明确产品要求；排序加唯一键，避免重复和漏项 |
| 测试依赖全量列表 | 大量 UI 用例失败 | 测试辅助改为 `pageSize=1000` 或逐页聚合；逐项更新断言 |
| Workflow 编辑器依赖全量 OP | 节点绑定和详情缺失 | 轻量列表 + 按 `opId` 拉详情 + 详情缓存 |
| 1000 条页面上限 | 超过 1000 条时无法一次展示 | OP 库提供翻页；下拉框通过关键词缩小范围 |

## 17. 已确认口径

- 范围：Client、OP、Workflow、Job、Runs 五个管理列表全部纳入。
- 执行历史三个 tab 不动。
- 筛选和搜索全部下沉后端，后端先过滤再分页。
- 严格分页：默认 `page=1`、`pageSize=10`，不再返回无界全量。
- 请求和响应统一使用 `pageSize`，不兼容旧的 `page_size`。
- 新增轻量 options 接口；Workflow 编辑器 OP 库按 1000 条/页查询。
- 每个列表独立保持当前 `pageSize`；翻页、筛选、刷新不重置 `pageSize`。
- 刷新或重新打开页面恢复初始分页和空筛选，不做持久化。
- Runs 自动刷新保持当前页码、当前 `pageSize` 和当前筛选条件。
- CLI 为保留快照序号，按 1000 条/页循环拉取筛选结果，终端只展示目标页。
