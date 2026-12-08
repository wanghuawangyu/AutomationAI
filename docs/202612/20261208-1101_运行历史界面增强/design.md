# 运行历史界面增强 —— 技术设计

## 1. 设计目标与约束

### 1.1 技术目标

把运行历史相关页面从“单一全局定时器 + 全量重绘”改为“当前视图决定刷新对象 + 状态快照 diff 更新”：

- 列表页刷新只更新状态变化的行，保留当前页码；结构变化才整页重建。
- Workflow 详情刷新只请求当前 Run，只更新头部状态与节点状态相关 DOM，不重绘画布。
- OP 详情不参与分层自动刷新，继续由 1 秒实时输出轮询在终态 404 后刷新。
- 自动刷新与手动刷新共用同一套状态比较逻辑。
- Workflow 详情地址栏与列表超链接一致，返回列表时清除详情参数。

### 1.2 既有约束

- 单页原生 JS，无构建链；只改 `resource/ui/`。
- 单函数体不超过 120 行。
- 不新增后端接口、数据库字段或迁移。
- 不改变 `GET /api/runs`、`GET /api/runs/{runId}`、实时输出接口的契约。
- 不改变 `general.poll_interval_ms` 的含义。
- 不引入 WebSocket / SSE，不做服务端分页。

## 2. 现状核对与设计边界

### 2.1 现状事实

- `resource/ui/index.html` 的 `startAutoRefresh()` 只有一个 `autoRefreshTimer`，固定调用 `refreshRuns()`。
- `refreshRuns()` 固定请求 `/api/runs` 后调用 `applyFilters()`；`applyFilters()` 末尾把 `currentPage` 重置为 1。
- `renderRunList()` 每次先删除 `table`、`.pagination`、`.run-card`，再整表重建。
- 自动刷新按钮 `#autoRefresh` 只在 `#view-list` 的页头内；进入 `#view-wf-detail` 后该页头不可见，因此当前并不存在“详情页可见的自动刷新入口”。
- `openWfDetail()` 只写内存 `currentWfRunId`，不写地址栏；`replaceOpDetailQuery()` 只服务 OP 详情。
- `refreshWfNodesFromRun()` 当前会调用 `renderExecCanvas()`，是全量重绘，不能直接复用于本次刷新。
- `#view-wf-detail` 当前没有右侧节点面板；`tests/ui/test_exec.py::test_tc_x3_execute_workflow` 明确断言 `.node-panel` 数量为 0。

### 2.2 设计边界与现状校正

- **Workflow 右侧节点面板**：当前实现不存在，本设计不新增面板。节点状态详情仍通过点击节点进入 OP 执行详情查看；Workflow 自动刷新只覆盖 Run 头部与画布节点。proposal 已按现状校正为“若存在则同步，当前不新增”，因此该项不再作为待确认项，也不阻塞其余设计。
- **Workflow 深链带 `stepId`**：仍按 Workflow 详情处理，高亮本次进入的节点；加载成功后地址栏归一为 `?runId=`，不保留 `stepId`。刷新不再重绘画布，所以本次会话内高亮不会被刷新清掉；整页重载后高亮丢失，这是“URL 与超链接一致”的既定取舍。
- **状态 diff 触发**：以 `status` 为主触发。`status` 不变时，耗时、结束时间、按钮等不更新；`status` 变化时一起更新这些派生字段。

## 3. 总体架构

### 3.1 分层

```text
浏览器地址栏 / 当前视图
        │
        ▼
activeView（唯一事实来源）
        │
        ├── list      → refreshRuns()      → GET /api/runs
        ├── wfDetail  → refreshWfRunStatus()  → GET /api/runs/{runId}
        └── opDetail  → 不启动分层刷新；opLive 1s 轮询独立运行
```

- `activeView` 在 `showView()` 内更新，取值 `list` / `wfDetail` / `opDetail`。
- 自动刷新定时器只保留一个，但每次 tick 调用 `refreshActiveView()`，由 `activeView` 分派，不再固定刷新列表。
- URL 是正常情况下的外部表达；`activeView` 是运行时权威。出现深链 `stepId` 等 URL 与视图形态不完全一致的场景，以 `activeView` 判断，避免误判为 OP 详情。
- OP 详情进入时停止自动刷新定时器；离开 OP 详情时，如果开关仍为开则恢复。OP 的 1 秒 `opLive` 不受该定时器影响。
- 初始化顺序：先置 `activeView='list'` 并首次 `refreshRuns()`；再 `initDeepLink()`；最后 `syncRefreshControls(activeView)`，仅在 `activeView !== 'opDetail'` 且开关为开时 `startAutoRefresh()`。避免深链 OP 在初始化末尾误启动列表轮询。

### 3.2 三条刷新链路

| 链路 | 入口 | 请求 | DOM 更新 |
| --- | --- | --- | --- |
| 列表 | `refreshRuns()` | `GET /api/runs` | 结构签名相同则行级 patch；不同则整页重建并保留页码 |
| Workflow 详情 | `refreshWfRunStatus()` | `GET /api/runs/{runId}` | Run 状态变化才更新头部；节点逐个比较状态后原地更新 |
| OP 详情 | `opLive` 1 秒轮询 | `GET /api/runs/{runId}/steps/{stepId}/output` | 保持现有逻辑；终态 404 后 `refreshOpAfterTerminal()` |

### 3.3 状态快照

内存快照，不落库：

```text
lastListStructure : string|null     列表筛选结果的 runId 顺序签名
lastWfRunStatus   : string|null     Workflow 当前 Run 的 status
currentWfNodes    : object          节点定义 + 最新状态（对象引用保持不变）
```

- 列表行状态直接读 DOM 的 `data-status`，不额外维护整表快照。
- Workflow 节点状态直接读 `currentWfNodes[id].status` 与 `noRecord`，比较后原地改。
- 所有刷新路径共用 `applyFilters(false)` / `applyWfRunDiff(run)`，避免自动与手动两套逻辑。

## 4. 模块划分与职责

### 4.1 视图与刷新调度

| 函数 | 职责 |
| --- | --- |
| `showView(name)` | 切换视图；更新 `activeView`；进入 OP 停止自动刷新；离开 OP 且开关为开则恢复；同步刷新按钮显隐 |
| `toggleAutoRefresh()` | 翻转唯一的 `autoRefreshOn` 状态，同步列表与 Workflow 两个视图入口的按钮文案/样式 |
| `setAutoRefreshUi(on)` | 把同一状态写到 `#autoRefresh` 与 `#wfAutoRefresh`，不新增第二个开关状态 |
| `startAutoRefresh()` | 若已有定时器或当前为 OP 详情则返回；否则 `setInterval(refreshActiveView, pollIntervalMs())` |
| `stopAutoRefresh()` | 清理唯一 timer |
| `restartAutoRefresh()` | 设置接口返回新间隔后，按当前开关与视图重建 timer |
| `refreshActiveView()` | 按 `activeView` 分派列表 / Workflow / 空操作 |
| `syncRefreshControls(view)` | 按视图控制 `#autoRefresh`、`#wfAutoRefresh`、`#manualRefreshBtn` 的可见性 |
| `manualRefresh()` | 只允许列表页；更新时间文案后调用 `refreshRuns()` |

按钮布局：

- `#autoRefresh` 保留在列表页头。
- 在 `#view-wf-detail` 的详情页头新增 `#wfAutoRefresh`，放在 `#wfHeadActions` 内但独立于动态按钮容器 `#wfActionButtons`；`#wfActionButtons` 使用 `display:flex; gap:8px` 保持按钮横排；`renderWfRunStatus()` 只写 `#wfActionButtons`，避免把自动刷新入口覆盖掉。它与列表按钮共用 `autoRefreshOn` 和 `toggleAutoRefresh()`；它不是第二个开关，只是同一开关在详情视图的可见入口。
- 手动刷新按钮增加 `id="manualRefreshBtn"`，仍只在列表页头。
- OP 详情不新增任何刷新按钮；进入 OP 后列表与 Workflow 视图都不可见，两个自动刷新入口自然隐藏。

初始化顺序：

1. `activeView = 'list'`。
2. 首次 `refreshRuns()`。
3. `syncRefreshControls('list')`。
4. 若 `autoRefreshOn` 为真，`startAutoRefresh()`。

### 4.2 列表模块

| 函数 | 职责 |
| --- | --- |
| `refreshRuns()` | 单飞请求 `/api/runs`，成功后 `applyFilters(false)`；失败保持当前 DOM |
| `applyFilters(resetPage)` | 计算筛选结果；`resetPage !== false`（默认 `true`）时回第 1 页并清空结构签名；`false` 时保留页码；按结构签名选择整页重建或行级 patch |
| `runListStructureKey()` | 返回当前筛选结果按顺序拼接的 `runId` 签名 |
| `renderRunList()` | 整页重建表格与分页；写入结构签名；保留当前页码并在越界时收敛 |
| `patchRunRows(pageData)` | 结构未变时，只 patch 状态变化的行；找不到对应行时回退整页重建 |
| `runRowHtml(r)` | 单行完整 HTML，供整页重建使用 |
| `runResultCellHtml(r)` | 结果徽标 + 耗时单元格，供整页重建和 patch 共用 |
| `runActionsHtml(r)` | 操作按钮 HTML，供整页重建和 patch 共用 |
| `patchRunRowById(runId, force)` | 供 `canRetryInfo()` 异步回填等单行强制刷新场景使用 |
| `currentPageData()` | 按 `currentPage/pageSize` 取当前页切片 |

行级 DOM 契约：

```html
<tr data-run-id="r01" data-status="running">
  <td><a class="run-name" href="index.html?runId=r01">...</a></td>
  <td>...</td>
  <td data-field="failed-node">-</td>
  <td>...</td>
  <td>...</td>
  <td data-field="result"><span class="badge ...">...</span> <span data-field="duration">1.2s</span></td>
  <td>...</td>
  <td data-field="actions">...</td>
</tr>
```

- 只有 `data-run-id`、`data-status`、`data-field="result"`、`data-field="failed-node"`、`data-field="actions"` 是刷新契约。
- 名称、Target、工作区、触发方式、创建时间不参与状态 patch。
- 结构签名相同且行存在时，`status` 相同立即 return，不触碰任何子节点。

### 4.3 Workflow 详情模块

| 函数 | 职责 |
| --- | --- |
| `openWfDetail(runId, select)` | 首次进入：抓取 Run + Workflow 定义，构建节点，渲染静态头部与完整画布，写 URL；失败关闭详情并提示 |
| `fetchWfDetailContext(runId)` | 并行请求 Run、Workflow 定义、OP 列表，返回上下文；Run 不存在/响应 error 时 reject |
| `createWfNodes(wf, run)` | 首次构建 `currentWfNodes`，保留节点对象供后续原地更新 |
| `renderWfStaticHead(run, wf, wfVersion)` | 标题、触发、工作区、版本、入参/出参、折叠区；只在首次进入执行 |
| `renderWfRunStatus(run, force)` | Run 状态徽标、耗时、开始/结束、失败/超时提示条、`#wfActionButtons` 内的操作按钮；diff 时 `status` 未变直接返回 |
| `applyWfRunDiff(run)` | 比较 Run 状态与每个节点状态；更新头部与节点；返回变化节点 ID |
| `applyWfNodeStates(run)` | 原地更新 `currentWfNodes`，仅当 `status` 或 `noRecord` 变化时加入 `changedIds`；不重建对象 |
| `refreshWfRunStatus()` | 详情页自动刷新入口；单飞请求当前 Run；404/错误只提示一次并挂起 |
| `refreshWfNodesFromRun(run)` | 保留旧调用名，内部改为 `applyWfRunDiff(run)`，不再 `renderExecCanvas()` |
| `showWfMissingOnce()` | 首次发现 Run 不存在时提示，置 `wfRunMissing`，后续 tick 跳过 |

详情刷新时序：

```plantuml
@startuml
actor User
participant "index.html" as UI
participant "GET /api/runs/{id}" as API
participant "WFCanvas" as Canvas

User -> UI: 打开 Workflow 详情
UI -> API: 首次：Run + Workflow + Ops
UI -> Canvas: render（唯一一次全量）
UI -> UI: replaceState(?runId=)

loop 自动刷新 tick
  UI -> API: GET /api/runs/{id}
  API --> UI: run
  UI -> UI: 比较 run.status
  alt status 变化
    UI -> UI: 更新头部状态/耗时/按钮
  end
  UI -> UI: 逐节点比较 status/noRecord
  alt 有节点变化
    UI -> Canvas: updateStatuses(changedIds)
  end
end
@enduml
```

- 自动刷新不重新请求 Workflow 定义，不调用 `renderExecCanvas()`。
- `currentWfNodes[id]` 必须原地修改，不能替换对象；画布节点点击闭包持有该对象引用。
- 节点 DOM 变化的触发条件只有 `status` 与 `noRecord`；`exitCode`、`error`、`inputs`、`outputs` 只在内存中更新，不单独触发 DOM 更新。当前没有右侧面板，这些字段不直接呈现在 Workflow 详情。
- `end` 节点状态由 `run.status === 'success'` 推导；`start` 固定 `success`。
- 只更新变化节点的 class、`.dn-state` 文本、`no-record`、`title`；不改变 left/top/width。
- 因 `edgeDashed` 依赖目标节点状态，`updateStatuses` 同步重算相关边颜色/虚实，不改边路径坐标。

### 4.4 画布共享模块

在 `resource/ui/workflow-canvas.js` 增加 `WFCanvas.updateStatuses(canvas, nodes, edges, opts, changedIds)`：

- 复用 `opts.nodeStatus`、`opts.edgeDashed`、`opts.nodeTitle`。
- 对 `changedIds` 中的节点：
  - 移除旧 `st-*`，写入新状态 class；
  - 切换 `no-record`；
  - 更新 `.dn-state` 文本；
  - 更新 `title`（无记录时追加说明）。
- 只更新目标节点属于 `changedIds` 的边：按 `data-from` / `data-to` 找到目标节点，重算颜色、`marker-end`、`stroke-dasharray`；边路径 `d` 不变。目标节点未变化的边不触碰 DOM。
- `drawEdge()` 增加 `data-from`、`data-to`、`data-condition`，供原地更新定位。
- 不修改 `WFCanvas.render()` 的全量渲染行为；编辑画布不受影响。

### 4.5 URL 模块

| 函数 | 职责 |
| --- | --- |
| `replaceWfDetailQuery(runId)` | 设置 `runId`，删除 `stepId/activationSeq/retrySeq`，`replaceState` 不新增历史 |
| `replaceOpDetailQuery(...)` | 保持现有 OP 详情参数写入 |
| `clearDetailQuery()` | 删除 `runId/stepId/activationSeq/retrySeq`，用于返回列表 |

- 列表名称链接仍是 `index.html?runId=<runId>`；点击后 `openRunById()` 成功进入 Workflow 详情，再调用 `replaceWfDetailQuery()`。
- 从 OP 详情返回 Workflow 详情：`showView('wfDetail')` 前用当前 `runId` 调 `replaceWfDetailQuery()`，再立即 `refreshWfRunStatus()`。
- `closeView()` 调 `clearDetailQuery()`，不重载页面。
- 深链带 `stepId` 的 Workflow：先按 `stepId` 计算 `currentWfHighlightId`，成功加载后 URL 归一为 `?runId=`。
- 地址栏写入失败（`history.replaceState` 不可用）不阻断页面，只保留内存状态。

## 5. 接口与数据契约

### 5.1 后端接口

无新增、无修改。使用现有：

- `GET /api/runs`：列表数据源，响应 `{ items, total, page, page_size }`。
- `GET /api/runs/{runId}`：详情与状态刷新数据源。
- `GET /api/runs/{runId}/steps/{stepId}/output`：OP 实时输出，语义不变。

### 5.2 前端函数契约

```text
refreshRuns() -> Promise<void>
  单飞；成功后 applyFilters(false)；失败不抛到全局

applyFilters(resetPage?: boolean) -> void
  resetPage !== false（默认 true）：currentPage=1，lastListStructure=null
  resetPage=false：保留 currentPage；越界时收敛

patchRunRows(pageData: Run[]) -> boolean
  true=已完成行级 patch；false=结构不匹配，调用方回退 renderRunList()

applyWfRunDiff(run: Run) -> string[]
  返回状态或 noRecord 发生变化的节点 ID；无变化返回 []

refreshWfRunStatus() -> Promise<void>
  仅在 activeView === 'wfDetail' 且 currentWfRunId 存在时请求
```

### 5.3 状态取值

沿用接口现有值，不新增枚举：

`waiting / running / terminating / success / failed / timeout / cancelled`

徽标文案与 class 复用现有映射：`badge-success / badge-failed / badge-timeout / badge-waiting / badge-terminating / badge-off / badge-running`。

## 6. 数据模型与存储

无数据库变更。仅前端内存：

| 状态 | 类型 | 生命周期 |
| --- | --- | --- |
| `activeView` | string | 页面会话 |
| `autoRefreshOn` | boolean | 页面会话，默认 `true` |
| `lastListStructure` | string/null | 列表筛选结果变化时更新 |
| `lastWfRunStatus` | string/null | 进入 Workflow 详情时重置 |
| `currentWfNodes` | object | 进入 Workflow 详情构建，刷新原地更新 |
| `wfRunMissing` | boolean | 进入 Workflow 详情重置；Run 不存在时置 true |
| `listRefreshInFlight` | boolean | 单飞锁 |
| `wfRefreshInFlight` | boolean | 单飞锁 |

## 7. 关键流程与异常

### 7.1 列表刷新

```text
tick / 手动刷新
  → refreshRuns()
  → GET /api/runs
  → applyFilters(false)
      → 计算 filtered
      → 若 currentPage > totalPages：currentPage = totalPages，强制整页
      → structureKey 与 lastListStructure 比较
         相同 → patchRunRows(currentPageData())
         不同 → renderRunList()
```

- `patchRunRows` 先确认 tbody 存在、行数一致、每个 `runId` 都能找到；任一不满足回退整页重建。
- `refreshRuns()` 先判断 `!res || res.error`，失败直接返回，不把错误对象当空列表；列表 DOM 保持原样。
- `status` 相同直接跳过；不比较耗时、不写文本。
- `status` 变化时更新整块结果单元格（徽标 + 耗时）、失败节点、操作按钮、`data-status`。
- 结构变化整页重建允许打断复制，但 `currentPage` 不重置。
- 筛选条件、搜索关键字、每页条数变化仍按现有交互回第 1 页。

### 7.2 Workflow 刷新

- 首次加载：`wfDetailSeq++`，记录本次代次；异步返回后代次不一致则丢弃；Run 不存在/加载失败时提示并关闭详情，不写 URL。
- 自动刷新：`wfRefreshInFlight` 为 true 时跳过本轮；请求返回后再次校验 `currentWfRunId` 与代次。
- `run.status` 未变：不写头部任何字段；仍逐节点比较。
- 节点状态变化：只 `updateStatuses`，不调用 `renderExecCanvas`，滚动位置、选中高亮、节点 DOM 引用保持不变。
- Run 不存在：首次 `alert('运行记录不存在')`，置 `wfRunMissing=true`，保留当前页面；后续 tick 跳过，直到重新进入详情。`mockFetch` 不透出 HTTP 状态码，以 `errorCode(run) === 'RUN_NOT_FOUND'` 或响应无 `runId` 判定。
- 请求异常（网络失败、普通 5xx）：静默保留当前 DOM；手动/自动都不弹连续错误。

### 7.3 OP 详情

- `showView('opDetail')` 调 `stopAutoRefresh()`；`showView('list'/'wfDetail')` 在开关为开时恢复。
- OP 的 `opLive` 启动、1 秒调度、404 回退完全不变。
- `refreshOpAfterTerminal()` 仍刷新当前 OP 记录；若来源为 `from-wf`，调用 `refreshWfNodesFromRun(run)`，该函数改为只做状态 diff，不再全量重绘画布。
- OP 页不显示自动/手动刷新入口；实时轮询与开关无耦合。

### 7.4 返回与 URL

- `closeView()`：清详情参数 → 重置 `currentWfRunId/currentWfNodes/currentWfHighlightId` → `showView('list')`。
- OP 返回 Workflow：写 `?runId=` → 切视图 → 立即刷新一次 Workflow 状态。
- 浏览器刷新：列表无参数；Workflow 只带 `runId`；OP 带完整三元组。深链解析仍走 `initDeepLink()`。

## 8. 技术选型与理由

| 选择 | 理由 | 未选方案 |
| --- | --- | --- |
| 状态 diff | 满足不打断复制、不重绘画布 | 每次重建后用 `requestAnimationFrame` 恢复滚动，仍会丢选中与节点引用 |
| 结构签名 + 行 patch | 实现简单、可回退；只比较当前页 | 虚拟 DOM 框架，引入构建链，违反项目约束 |
| `activeView` 分派 | 兼容深链 `stepId` 与 URL/视图暂时不一致 | 仅按 URL 参数判断，会把 Workflow 深链误判为 OP |
| 原地更新节点对象 | 保留画布点击闭包与选中态 | 重建 `currentWfNodes`，闭包指向旧对象，点击状态失真 |
| `replaceState` | 不新增历史、不重载 | `pushState` 会产生多余返回栈 |
| 同一开关双视图入口 | 列表页头在详情视图不可见，必须提供可见入口 | 新增独立开关，违反“不新增开关” |

## 9. 性能与容量

- 列表每次 tick 只发 1 个 `/api/runs`；patch 成本 O(当前页行数)，默认 10 行。
- Workflow 每次 tick 只发 1 个 `/api/runs/{runId}`；diff 成本 O(节点数)，通常 < 50。
- 不重复请求 Workflow 定义与 OP 列表。
- 单飞锁避免慢请求叠加；连续快速变化只保证最终状态。
- 不新增缓存、不做服务端分页改造。

## 10. 兼容性与回归

- 现有列表筛选、分页、导出、重试、重跑、终止逻辑不变。
- 现有 OP 详情深链、执行记录切换、实时输出、404 回退不变。
- 现有 Workflow 画布自适应宽度、横向滚动、无记录节点置灰、点击下钻不变。
- `WFCanvas.render()` 的编辑画布调用方不受 `updateStatuses` 影响。
- 旧 URL `?runId=&stepId=&activationSeq=&retrySeq=` 仍可打开；Workflow 场景打开后归一为 `?runId=`。

## 11. 可测性与可观测性

- 列表行提供 `data-run-id`、`data-status`、`data-field`，测试可直接断言 DOM 身份与字段。
- Workflow 节点已有 `data-node`，边增加 `data-from/data-to`，测试可断言未重建。
- 不新增日志、指标；前端错误保持静默或单次提示，避免轮询刷屏。
- 自动化用例放在 `tests/ui/test_refresh_layers.py`，复用 `tests/ui/conftest.py` 的后端进程与数据库注入能力。

## 12. 风险与现状校正

| 编号 | 风险/现状 | 影响 | 处理 |
| --- | --- | --- | --- |
| P1 | Workflow 详情当前无右侧节点面板，proposal 原描述假设其存在 | 该项无法按字面验收 | 已按现状校正 proposal：若存在则同步，当前不新增；节点详情走 OP 详情。若后续新增面板，另立 UI 需求 |
| P2 | Workflow 深链 `stepId` 归一为 `?runId=` 后，整页重载丢失高亮 | 深链高亮不能跨刷新保持 | 按 proposal 的 URL 一致性优先；本次会话内不重绘画布，高亮保留 |
| P3 | 仅 `status` 触发导致耗时在运行中不递增 | 用户看到的是上次状态变化时的耗时 | 已由 proposal 明确接受；不按秒刷新 |
| P4 | 列表结构变化整页重建会打断复制 | 复制中的文本丢失 | 仅结构变化路径；状态变化路径保证不打断 |
| P5 | `canRetryInfo()` 异步回填可能在全量渲染后到达 | 按钮可用性短暂不一致 | 改为 `patchRunRowById(runId, true)` 单行强制更新 |

## 13. 追溯关系

| 设计章节 | 承接的 proposal 条目 |
| --- | --- |
| §3 总体架构、§4.1 调度 | §4.2 当前视图决定刷新对象、§5.4 刷新按钮 |
| §4.2 列表模块 | §4.1 状态变化口径、§5.1 列表页 |
| §4.3 Workflow、§4.4 画布 | §5.2 Workflow 执行详情 |
| §4.5 URL | §4.3 URL 同步 |
| §7.1 列表异常 | §5.1 第 4/7 条、§8 风险 1/2 |
| §7.2 Workflow 异常 | §5.2 第 8 条、§8 风险 3/4 |
| §7.3 OP | §5.3 OP 执行详情 |
| §8 技术选型 | §6 约束、§8 风险 5 |
