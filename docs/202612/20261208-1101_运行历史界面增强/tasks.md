# 运行历史界面增强 —— 任务清单

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 建立按视图刷新的骨架与 URL 同步 | `activeView` 调度、唯一开关、Workflow 自动刷新入口、URL 读写 | 列表/Workflow/OP 三视图切换时定时器行为正确；Workflow 左键进入后 URL 为 `?runId=` |
| M2 | 列表页保页码与行级 diff | 结构签名、行 patch、canRetry 单行更新、单飞请求 | 第 2 页刷新不跳页；状态变化不重建行；结构变化整页重建但保页码 |
| M3 | Workflow 详情分层刷新 | 详情加载拆分、Run/节点 diff、画布原地更新 | 自动刷新只请求当前 Run；节点 DOM 不重建；滚动/高亮保持 |
| M4 | 集成测试与回归 | `tests/ui/test_refresh_layers.py`、回归结果、文档校验 | 新增用例全部通过，既有 UI/Rust 用例无回归 |

## 2. 任务清单

### M1 刷新调度与 URL 骨架

#### T1.1 引入 `activeView` 与唯一自动刷新状态

- **描述**：在 `resource/ui/index.html` 增加 `activeView`、`autoRefreshOn`；把 `startAutoRefresh()` 的固定 `refreshRuns` 改为 `refreshActiveView()`；按 `list/wfDetail/opDetail` 分派；进入 OP 停止定时器，离开 OP 恢复；页面初始化时先设 `activeView='list'` 并首次 `refreshRuns()`，`initDeepLink()` 后仅在非 OP 视图启动 timer。
- **涉及**：`index.html` 的 `showView`、`startAutoRefresh`、`stopAutoRefresh`、`restartAutoRefresh`、`refreshActiveView`、`autoRefreshBtn` 事件、页面初始化段。
- **产出**：单一 timer、单一布尔开关、视图分派函数。
- **完成判据**：
  - 首屏列表正常加载，`activeView === 'list'`。
  - `activeView === 'opDetail'` 时 `autoRefreshTimer` 为 null。
  - 从 OP 返回列表/Workflow 且开关为开时，timer 重新建立。
  - 不存在第二个独立开关变量。
- **回滚点**：仅前端脚本，回退本任务不涉及数据。

#### T1.2 增加 Workflow 自动刷新入口并统一按钮状态

- **描述**：在 `#view-wf-detail` 的 `#wfHeadActions` 内增加静态 `#wfAutoRefresh`，并新增 `#wfActionButtons` 承载动态动作按钮，避免 `renderWfRunStatus()` 覆盖自动刷新入口；列表 `#autoRefresh` 保留；两者共用 `autoRefreshOn` 与 `toggleAutoRefresh()`；新增 `setAutoRefreshUi(on)` 同步文案/class；手动刷新按钮加 `id="manualRefreshBtn"`；`showView()` 同步三个视图的入口显隐。
- **涉及**：`index.html` 的 `#view-wf-detail` 页头、`#view-list` 页头、`setAutoRefreshUi`、`toggleAutoRefresh`、`syncRefreshControls`。
- **产出**：列表和 Workflow 详情都有可见自动刷新入口，OP 无入口。
- **完成判据**：
  - 列表：`#autoRefresh` 可见，`#manualRefreshBtn` 可见。
  - Workflow 详情：`#wfAutoRefresh` 可见，`#autoRefresh` 不可见。
  - OP 详情：三个按钮均不可见。
  - 任一入口切换后，另一入口文案一致。
- **回滚点**：删除 `#wfAutoRefresh` 与同步函数即可恢复单入口。

#### T1.3 URL 读写与返回链路

- **描述**：新增 `replaceWfDetailQuery(runId)`、`clearDetailQuery()`；`openWfDetail()` 首次加载成功后写 `?runId=` 并删除 `stepId/activationSeq/retrySeq`；`closeView()` 清详情参数；OP 返回 Workflow 时恢复 `?runId=` 并立即刷新一次。
- **涉及**：`index.html` 的 `replaceWfDetailQuery`、`clearDetailQuery`、`openWfDetail`、`closeView`、`renderOpDetailHead` 的返回按钮、`showView`。
- **产出**：三个视图的 URL 形态与返回链路。
- **完成判据**：
  - 列表点击 Workflow 名称后 URL 为 `index.html?runId=<id>`。
  - OP 返回 Workflow 后 URL 为 `?runId=<id>`，无三元组。
  - 返回列表后 URL 无 `runId/stepId/activationSeq/retrySeq`。
  - 深链 `stepId` 的 Workflow 打开后 URL 归一为 `?runId=`。
- **回滚点**：URL 写入函数独立，可单独回退而不影响 DOM。

### M2 列表页保页码与行级 diff

#### T2.1 `applyFilters` 支持保留页码

- **描述**：给 `applyFilters(resetPage)` 增加参数；筛选/搜索事件调用默认 `true`，刷新链路调用 `false`；`resetPage=true` 时 `currentPage=1` 且清空结构签名；`false` 时保留页码并在越界时收敛。
- **涉及**：`index.html` 的 `applyFilters`、`refreshRuns`、`changePage`、`changePageSize`、所有 `oninput/onchange` 调用点。
- **产出**：刷新不跳页；筛选仍回第 1 页。
- **完成判据**：
  - 第 2 页点击 `#manualRefreshBtn` 后 `#pageInfo` 仍为 `2 / 2`。
  - 输入搜索关键字后回第 1 页。
  - 每页条数变化回第 1 页。
- **回滚点**：参数默认 `true`，回退时保持原行为。

#### T2.2 建立列表行 DOM 契约并抽出行 HTML 函数

- **描述**：把 `renderRunList()` 中的行 HTML 拆为 `runRowHtml(r)`、`runResultCellHtml(r)`、`runActionsHtml(r)`、`failedNodeText(r)`、`runBadgeOf(r)`；行增加 `data-run-id`、`data-status`，结果/失败节点/操作列增加 `data-field`；整页重建继续使用这些函数。
- **涉及**：`index.html` 的 `renderRunList` 及新增行渲染函数。
- **产出**：整页重建与行 patch 共用同一份 HTML 生成逻辑。
- **完成判据**：
  - 现有列表视觉、列宽、按钮、链接不变。
  - 每行都有 `data-run-id` 与 `data-status`。
  - 结果单元格含 `data-field="result"`，失败节点含 `data-field="failed-node"`，操作列含 `data-field="actions"`。
  - 新增/修改函数体均不超过 120 行。
- **回滚点**：单行 HTML 函数可回退到原内联拼接。

#### T2.3 结构签名与行级 patch

- **描述**：新增 `runListStructureKey()`、`currentPageData()`、`patchRunRows(pageData)`；`applyFilters(false)` 比较签名，相同则 patch，不同则 `renderRunList()`；`patchRunRows` 找不到行/行数不一致时回退整页重建；`renderRunList()` 写入 `lastListStructure`。
- **涉及**：`index.html` 的 `lastListStructure`、`applyFilters`、`renderRunList`、`patchRunRows`、`currentPageData`。
- **产出**：仅状态变化不重建表格；结构变化整页重建但保页码。
- **完成判据**：
  - 状态变化的行 DOM 引用不变，名称/Target/工作区/触发/创建时间不重写。
  - 结果、失败节点、操作按钮随状态更新。
  - 新增/删除 Run 时整页重建，`currentPage` 保持；越界收敛。
  - 状态未变化的行不写任何子节点。
- **回滚点**：`lastListStructure=null` 即强制走原整页重建。

#### T2.4 canRetry 异步回填改为单行 patch

- **描述**：`canRetryInfo()` 的异步回调不再 `renderRunList()`，改为 `patchRunRowById(rid, true)`；仅强制刷新该行的操作列与状态衍生字段，不重建全表。
- **涉及**：`index.html` 的 `canRetryInfo`、`patchRunRowById`。
- **产出**：异步按钮可用性不打断列表。
- **完成判据**：
  - 回调到达后目标行 DOM 引用不变。
  - 操作按钮按 `canRetry` 更新。
  - 其他行不受影响。
- **回滚点**：回调恢复为整页重建即可。

#### T2.5 列表刷新单飞与失败保持

- **描述**：增加 `listRefreshInFlight`；`refreshRuns()` 在途时复用当前 Promise/直接返回；先判断 `!res || res.error`，失败不 `alert`、不把错误响应当空列表、不清空 DOM；手动刷新仍更新时间文案。
- **涉及**：`index.html` 的 `refreshRuns`、`manualRefresh`。
- **产出**：慢请求不叠加；自动刷新失败不刷屏。
- **完成判据**：
  - 连续点击手动刷新不会并发多个 `/api/runs`。
  - 接口失败时列表保持原样。
- **回滚点**：移除单飞锁不影响功能。

### M3 Workflow 详情分层刷新

#### T3.1 拆分 `openWfDetail`

- **描述**：把首次加载拆为 `fetchWfDetailContext(runId)`、`createWfNodes(wf, run)`、`renderWfStaticHead(run, wf, wfVersion)`、`renderWfRunStatus(run, force)`；`openWfDetail()` 只负责编排、代次、URL、切视图；Run 不存在或加载失败时 `alert` 并关闭详情，不写 URL。
- **涉及**：`index.html` 的 `openWfDetail` 及新增函数。
- **产出**：每个函数职责单一且 <120 行；首次渲染行为不变；失败不留下半初始化页面。
- **完成判据**：
  - 首次进入 Workflow 详情，标题、触发、工作区、版本、入参/出参、画布、头部按钮与改造前一致。
  - `openWfDetail` 函数体不超过 120 行。
  - `/api/runs/{id}` 返回 404 时提示且停留在列表。
- **回滚点**：保留原 `openWfDetail` 备份逻辑，可整体回退。

#### T3.2 Run 状态 diff 渲染

- **描述**：`renderWfRunStatus(run, force)` 更新状态徽标、耗时、开始/结束、失败/超时提示条、`#wfActionButtons` 内的操作按钮；`force=false` 时若 `run.status === lastWfRunStatus` 直接返回；`applyWfRunDiff(run)` 负责比较与调用。
- **涉及**：`index.html` 的 `lastWfRunStatus`、`renderWfRunStatus`、`applyWfRunDiff`。
- **产出**：Run 状态不变时头部 DOM 不动；变化时派生字段一起更新。
- **完成判据**：
  - 连续 tick 且状态不变，`#wfInfoStatus`/耗时/按钮 `outerHTML` 不变。
  - 状态从 running → success 时，状态、耗时、结束时间、按钮同步更新。
- **回滚点**：`force=true` 即恢复每次全量写头部。

#### T3.3 节点状态原地 diff

- **描述**：`applyWfNodeStates(run)` 原地修改 `currentWfNodes`，更新 `status`、`noRecord`、`exitCode`、`error`、`inputs`、`outputs`；只有 `status` 或 `noRecord` 变化时把节点加入 `changedIds`；`end` 节点按 Run 状态推导；`start` 固定 success；不替换节点对象。
- **涉及**：`index.html` 的 `currentWfNodes`、`applyWfNodeStates`、`applyWfRunDiff`、`refreshWfNodesFromRun`。
- **产出**：节点对象引用稳定，变化节点可定位。
- **完成判据**：
  - 同一节点在刷新前后是同一个 JS 对象。
  - 状态未变化返回空数组。
  - 状态变化返回对应节点 ID。
- **回滚点**：可由 `createWfNodes` 重建，但会丢失节点引用，仅作降级。

#### T3.4 `WFCanvas.updateStatuses` 原地更新画布

- **描述**：在 `workflow-canvas.js` 增加 `updateStatuses(canvas, nodes, edges, opts, changedIds)`；只更新变化节点的 `st-*`、`.dn-state`、`no-record`、`title`；边增加 `data-from/data-to/data-condition`，只对目标节点属于 `changedIds` 的边重算颜色、箭头、虚线，不改路径 `d`。
- **涉及**：`workflow-canvas.js` 的 `drawEdge`、`buildNodeEl`、`updateStatuses`、导出对象。
- **产出**：画布状态原地更新，不重绘。
- **完成判据**：
  - 节点 `left/top/width` 不变，元素引用不变。
  - 状态 class 与 `.dn-state` 文本正确。
  - 入边虚线随目标节点状态变化，路径 `d` 不变。
  - 编辑画布 `WFCanvas.render` 行为不变。
- **回滚点**：不调用 `updateStatuses` 即回到原全量 `renderExecCanvas`。

#### T3.5 Workflow 刷新生命周期

- **描述**：新增 `wfDetailSeq`、`wfRefreshInFlight`、`wfRunMissing`；`refreshWfRunStatus()` 只请求 `/api/runs/{runId}`，先区分 404 与普通请求失败；代次不符丢弃；在途跳过；Run 不存在只提示一次并挂起；普通失败保留 DOM。
- **涉及**：`index.html` 的 `refreshWfRunStatus`、`showWfMissingOnce`、`openWfDetail`、`closeView`、`refreshActiveView`。
- **产出**：稳定、单飞、可恢复的详情刷新。
- **完成判据**：
  - 自动刷新只出现 `/api/runs/{id}`，不出现 `/api/runs`。
  - Run 删除后只弹一次提示，页面不跳转。
  - 切换 Run 后旧请求不回写。
- **回滚点**：关闭 `refreshActiveView` 的 wf 分支即停止详情刷新。

#### T3.6 OP 详情与 Workflow 状态联动

- **描述**：`refreshOpAfterTerminal()` 的 `refreshWfNodesFromRun(run)` 改为只做 `applyWfRunDiff(run)`，不再 `renderExecCanvas()`；从 OP 返回 Workflow 时立即刷新一次。
- **涉及**：`index.html` 的 `refreshOpAfterTerminal`、`refreshWfNodesFromRun`、`renderOpDetailHead` 返回按钮。
- **产出**：OP 终态回写不重绘 Workflow 画布；返回后状态最新。
- **完成判据**：
  - OP 终态刷新后 Workflow 节点对象引用不变。
  - 返回 Workflow 后头部/节点状态与 Run 一致。
- **回滚点**：恢复原 `refreshWfNodesFromRun` 全量渲染仅影响性能与选中态。

### M4 测试与回归

#### T4.1 新增列表刷新用例

- **描述**：新建 `tests/ui/test_refresh_layers.py`，实现 TC-RL-01 至 TC-RL-06；使用 `db_inject`/sqlite 更新状态；用元素引用判断未重建；用 selection 判断复制未中断。
- **涉及**：`tests/ui/test_refresh_layers.py`。
- **产出**：列表保页码与 diff 的自动化覆盖。
- **完成判据**：
  - 6 个列表用例全部通过。
  - 失败时能定位到页码、行引用或字段。
- **回滚点**：测试文件独立，可删除。

#### T4.2 新增 Workflow 刷新用例

- **描述**：实现 TC-WF-01 至 TC-WF-04；覆盖只请求当前 Run、头部/节点 diff、DOM 引用稳定、滚动/高亮保持、Run 不存在单次提示。TC-WF-02 前置需把 `r07` 的 `step_records.step_id` 从 `st_op` 改为 `n-op`，使步骤与 Workflow 节点匹配。
- **涉及**：`tests/ui/test_refresh_layers.py`。
- **产出**：Workflow 分层刷新覆盖。
- **完成判据**：
  - 4 个 Workflow 用例全部通过。
  - 请求记录中断言无列表请求。
- **回滚点**：测试文件独立。

#### T4.3 新增 URL、控件、OP 用例

- **描述**：实现 TC-URL-01 至 TC-URL-03、TC-OP-01、TC-UI-01 至 TC-UI-03；覆盖地址栏、返回链路、入口显隐、OP 无列表请求、无右侧面板现状。TC-URL-02/TC-UI-03 前置需把 `r07` 的 `step_records.step_id` 改为 `n-op`；TC-OP-01 需插入一条运行中的虚拟 OP Run `vop-run` 与对应 running step，不能使用终态 `vop0`。
- **涉及**：`tests/ui/test_refresh_layers.py`。
- **产出**：URL/控件/OP 边界覆盖。
- **完成判据**：
  - 7 个用例全部通过。
  - URL 断言精确到 query 参数集合。
- **回滚点**：测试文件独立。

#### T4.4 全量 UI 与 Rust 回归

- **描述**：运行新增用例、`test_runs.py`、`test_history.py`、`test_exec.py`、`test_live_output.py`、`test_live_output_real.py`；运行 `cargo test`；检查控制台无未捕获异常。
- **涉及**：无代码改动，仅验证。
- **产出**：回归结果记录。
- **完成判据**：
  - 新增用例全部通过。
  - 既有 UI 用例无回归。
  - `cargo test` 全部通过。
- **回滚点**：按失败用例回退对应里程碑。

#### T4.5 文档一致性、换行与函数长度检查

- **描述**：校验 `proposal.md`、`design.md`、`use-case.md`、`test-case.md`、`tasks.md` 术语与追溯一致；检查 `.md` 为 UTF-8 无 BOM + LF；检查新增/修改函数 <120 行；确认无后端/数据库改动。
- **涉及**：需求目录全部文档、`resource/ui/index.html`、`resource/ui/workflow-canvas.js`。
- **产出**：可提交的文档与代码状态（不自动提交）。
- **完成判据**：
  - 五份文档无矛盾、无失效引用。
  - 换行与编码符合规范。
  - `git status` 只包含本次预期文件。
- **回滚点**：文档可单独回退，不影响代码。

## 3. 实现顺序与依赖

```text
M1
  T1.1 → T1.2 → T1.3
        │
        ▼
M2
  T2.1 → T2.2 → T2.3 → T2.4 → T2.5
        │
        ▼
M3
  T3.1 → T3.2 → T3.3 → T3.4 → T3.5 → T3.6
        │
        ▼
M4
  T4.1 → T4.2 → T4.3 → T4.4 → T4.5
```

- 全部串行；T2 与 T3 不并行，避免同时改 `index.html` 造成冲突。
- T1.3 的 `replaceWfDetailQuery` 是 T3.1 首次加载的前置。
- T3.2 依赖 T3.1 的拆分；T3.4 依赖 T3.3 的 `changedIds`。
- T4.1 可在 M2 完成后先写并跑，但必须在 T4.4 前完成。

## 4. 外部依赖

| 依赖 | 说明 |
| --- | --- |
| 后端 exe | `D:\cargo_target\debug\ai-automation.exe`，本次不改 Rust，可直接复用 |
| Python | `C:\develop\Python312\python.exe` |
| Playwright 包 | `C:\develop\Doubao\app\task-mode-resource\python-packages` |
| 测试数据 | `tests/fixtures/tc_r1/seed.sql`、`tests/ui/test_history.py` 的 `history_seed` |
| 浏览器 | Playwright Chromium |

## 5. 完成判据与命令

### 5.1 新增用例

```powershell
$env:PYTHONHOME=''
$env:PYTHONPATH='C:\develop\Doubao\app\task-mode-resource\python-packages'
Set-Location 'F:\project\workflow\tests\ui'
& 'C:\develop\Python312\python.exe' -m pytest test_refresh_layers.py -q
```

### 5.2 既有 UI 回归

```powershell
$env:PYTHONHOME=''
$env:PYTHONPATH='C:\develop\Doubao\app\task-mode-resource\python-packages'
Set-Location 'F:\project\workflow\tests\ui'
& 'C:\develop\Python312\python.exe' -m pytest test_runs.py test_history.py test_exec.py test_live_output.py test_live_output_real.py -q
```

### 5.3 Rust 回归

```powershell
$env:CARGO_TARGET_DIR='D:\cargo_target'
Set-Location 'F:\project\workflow'
cargo test
```

### 5.4 手工验收

- 列表第 2 页，等待自动刷新，页码不变；复制名称列文本不丢。
- Workflow 详情运行中，观察节点徽标变化，画布不闪、滚动条位置不跳。
- 列表点击 Workflow 名称，地址栏出现 `?runId=`；刷新页面能恢复详情。
- OP 详情等待实时输出，地址栏为三元组；返回 Workflow 后为 `?runId=`。
- OP 详情不出现刷新按钮；Workflow 详情只有自动刷新入口。

## 6. 范围排除

- 不新增 Workflow 右侧节点面板（现状不存在，另立需求）。
- 不新增自动刷新开关或配置项。
- 不新增后端 API、数据库字段、迁移。
- 不引入 WebSocket / SSE。
- 不做服务端分页。
- 不重构运行历史整体视觉。
- 不改变筛选参数、导出、重试、重跑、终止逻辑。
- 不改变 OP 实时输出接口、间隔、404 语义。

## 7. 风险、阻塞与回退

| 编号 | 风险/阻塞 | 降级或回退 |
| --- | --- | --- |
| R1 | 行 patch 与现有异步 `canRetry` 竞争 | T2.4 单行强制刷新；仍异常则回退整页重建 |
| R2 | 节点对象被替换导致点击闭包失效 | T3.3 原地修改；禁止重建 `currentWfNodes` |
| R3 | `updateStatuses` 改坏编辑画布 | 只在新函数内操作，`render` 不动；回归 `test_workflow.py` |
| R4 | 轮询间隔过短导致测试抖动 | 测试设 400ms，等待上限 5s；必要时提高至 800ms |
| R5 | 深链 `stepId` 归一后高亮丢失 | 本次会话不重绘画布；整页重载丢失作为既定取舍 |
| R6 | 右侧面板需求无法按字面验收 | 已按现状校正 proposal：不新增 UI，节点下钻保持原行为；后续如新增面板另立需求 |

## 8. 追溯关系

| 里程碑/任务 | 对应 `proposal.md` | 对应 `design.md` |
| --- | --- | --- |
| M1 / T1.1 | §4.2 当前视图决定刷新对象、§5.4 | §3.1、§4.1 |
| M1 / T1.2 | §5.4 刷新按钮 | §4.1、§8 |
| M1 / T1.3 | §4.3 URL 同步、§5.2 第 8 条 | §4.5、§7.4 |
| M2 / T2.1 | §5.1 第 1、8 条 | §4.2、§7.1 |
| M2 / T2.2 | §5.1 第 5、6 条 | §4.2、§5.2 |
| M2 / T2.3 | §5.1 第 3、4、7 条 | §4.2、§7.1 |
| M2 / T2.4 | §5.1 第 6 条 | §12 P5 |
| M2 / T2.5 | §5.5 第 5 条 | §9 |
| M3 / T3.1 | §5.2 第 1 条 | §4.3 |
| M3 / T3.2 | §5.2 第 2 条 | §4.3、§7.2 |
| M3 / T3.3 | §5.2 第 3、4 条 | §4.3、§7.2 |
| M3 / T3.4 | §5.2 第 5 条 | §4.4 |
| M3 / T3.5 | §5.2 第 8 条 | §7.2 |
| M3 / T3.6 | §5.3 | §7.3 |
| M4 / T4.1-T4.3 | §7 验收 1-11 | §11、`test-case.md` |
| M4 / T4.4-T4.5 | §6 约束、§7 验收 12 | §10、§11 |
