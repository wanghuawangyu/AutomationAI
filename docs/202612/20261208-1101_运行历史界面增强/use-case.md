# 运行历史界面增强 —— 用例

## 1. 参与者

| 参与者 | 说明 |
| --- | --- |
| 运维/开发人员 | 在浏览器中查看运行历史、Workflow 执行详情、OP 执行详情 |
| 运行历史页面 | `resource/ui/index.html`，承载三个视图与刷新调度 |
| 后端 API | 现有 `/api/runs`、`/api/runs/{runId}`、实时输出接口 |
| 自动刷新定时器 | 按 `general.poll_interval_ms` 触发的单一定时器 |
| OP 实时轮询 | OP 详情内 1 秒输出轮询，独立于自动刷新开关 |

## 2. 用例总览

| 编号 | 名称 | 主视图 | 对应验收 |
| --- | --- | --- | --- |
| UC-01 | 列表自动刷新保留页码与复制 | 列表 | 1、2、3、4 |
| UC-02 | 列表结构变化保留页码 | 列表 | 3 |
| UC-03 | Workflow 详情自动刷新状态 | Workflow 详情 | 5、6、7 |
| UC-04 | Workflow 详情 Run 不存在 | Workflow 详情 | 6（异常分支） |
| UC-05 | 列表进入 Workflow 详情同步 URL | 列表 → Workflow | 8 |
| UC-06 | OP 详情返回 Workflow / 列表 | OP → Workflow/列表 | 9 |
| UC-07 | OP 详情实时输出独立于自动刷新 | OP 详情 | 10 |
| UC-08 | 刷新入口按视图显隐 | 三个视图 | 11 |
| UC-09 | 深链 `stepId` 的 Workflow 不被误判 | 深链 → Workflow | 8、9 |
| UC-10 | 不新增开关/接口/字段 | 全局 | 12 |

## 3. 用例详述

### UC-01 列表自动刷新保留页码与复制

**前置条件**

- 列表有超过 1 页数据，当前在第 2 页。
- 自动刷新为开。
- 用户在某行非状态列选中了一段文本。

**主流程**

1. 定时器 tick，`refreshActiveView()` 识别 `activeView === 'list'`。
2. `refreshRuns()` 请求 `/api/runs`。
3. `applyFilters(false)` 重新计算筛选结果，不重置 `currentPage`。
4. 结构签名与上次一致，`patchRunRows()` 逐行比较 `data-status`。
5. 只有状态变化的行更新结果单元格、失败节点、操作按钮。
6. 页码仍为第 2 页，用户选中的文本仍在。

**异常流程**

- 请求失败：保留原 DOM，不跳页、不清空列表。
- 当前页超出新总页数：收敛到最后一页并整页重建。
- 找不到对应行：回退整页重建，仍保留页码。

**后置条件**

- 页面状态与后端最新列表一致；未变化行 DOM 未触碰。

### UC-02 列表结构变化保留页码

**前置条件**

- 列表有 11 条数据，当前第 2 页。

**主流程**

1. 后端新增或删除 Run。
2. 自动或手动刷新后，结构签名变化。
3. `renderRunList()` 整页重建表格与分页。
4. `currentPage` 保持为 2；若总页数不足则收敛。

**异常流程**

- 新增后总页数仍为 2：第 2 页显示新的两条数据。
- 删除后只剩 1 页：收敛到第 1 页。

### UC-03 Workflow 详情自动刷新状态

**前置条件**

- 已打开某个 Workflow Run 详情，`activeView === 'wfDetail'`。
- 自动刷新为开。
- 画布已渲染，用户设置了横向滚动位置并选中了高亮节点。

**主流程**

1. 定时器 tick，`refreshActiveView()` 分派到 `refreshWfRunStatus()`。
2. 只请求 `GET /api/runs/{runId}`，不请求 `/api/runs`，不请求 Workflow 定义。
3. 比较 `run.status`：
   - 变化：更新头部状态徽标、耗时、结束时间、失败/超时提示条、头部操作按钮。
   - 未变：头部 DOM 不写。
4. 逐节点比较 `currentWfNodes[id].status` 与 `noRecord`。
5. 有变化时调用 `WFCanvas.updateStatuses()`：只改节点 class、状态文本、无记录样式、相关边虚实。
6. 画布不重绘，节点 DOM 引用、横向滚动、选中高亮保持不变。

**异常流程**

- 请求失败：保留当前 DOM，下一轮继续。
- 请求返回时已切到其他 Run/视图：按代次丢弃，不回写。
- 上一轮请求未完成：本轮跳过，避免叠加。

### UC-04 Workflow 详情 Run 不存在

**前置条件**

- Workflow 详情已打开。

**主流程**

1. 自动刷新请求返回 404 或错误对象。
2. 首次提示“运行记录不存在”。
3. 保留当前页面，不自动跳回列表。
4. 置 `wfRunMissing`，后续 tick 跳过。

**后置条件**

- 用户仍可手动返回列表；重新进入其他 Run 时重置标记。

### UC-05 列表进入 Workflow 详情同步 URL

**前置条件**

- 列表中存在 Workflow 类型的 Run。

**主流程**

1. 用户左键点击 Run 名称。
2. `openRunById()` 判断 target 为 workflow，调用 `openWfDetail(runId)`。
3. 首次加载成功后执行 `replaceWfDetailQuery(runId)`。
4. 地址栏变为 `index.html?runId=<runId>`，与名称超链接一致，不新增历史记录。
5. 刷新页面可通过该 URL 恢复 Workflow 详情。

**异常流程**

- Run 不存在：提示并停留列表，不写详情 URL。
- `history.replaceState` 不可用：页面正常打开，仅地址栏不同步。

### UC-06 OP 详情返回 Workflow / 列表

**前置条件**

- 从 Workflow 画布点击节点进入 OP 详情。

**主流程**

1. OP 详情地址栏为 `runId + stepId + activationSeq + retrySeq`。
2. 用户点击“← 返回 Workflow 执行详情”。
3. 用当前 Run 调 `replaceWfDetailQuery()`，地址栏恢复 `?runId=`。
4. 切回 Workflow 视图并立即刷新一次状态。
5. 若从列表进入 OP 详情，返回时 `clearDetailQuery()`，地址栏回到 `index.html`。

### UC-07 OP 详情实时输出独立于自动刷新

**前置条件**

- OP 详情正在展示运行中的记录。
- 自动刷新开关为开或关。

**主流程**

1. `showView('opDetail')` 停止分层自动刷新定时器。
2. `opLive` 仍按 1 秒调度请求输出接口。
3. 收到 `404 OUTPUT_NOT_FOUND` 后执行现有 `refreshOpAfterTerminal()`。
4. 返回列表或 Workflow 详情时，若开关为开则恢复定时器。

**异常流程**

- 自动刷新关闭：OP 实时输出不受影响。
- 自动刷新开启：OP 页也不会产生 `/api/runs` 列表请求。

### UC-08 刷新入口按视图显隐

| 视图 | 自动刷新 | 手动刷新 |
| --- | --- | --- |
| 列表 | 可见 | 可见 |
| Workflow 详情 | 可见（`#wfAutoRefresh`，同一开关） | 不可见 |
| OP 详情 | 不可见 | 不可见 |

**主流程**

1. `showView()` 更新 `activeView`。
2. 列表页头只在列表视图可见；Workflow 页头按钮只在 Workflow 视图可见；OP 视图无刷新按钮。
3. 两个自动刷新入口共用 `autoRefreshOn`，任一入口切换后另一入口文案同步。

### UC-09 深链 `stepId` 的 Workflow 不被误判

**前置条件**

- URL 为 `index.html?runId=<workflowRun>&stepId=<nodeId>&activationSeq=&retrySeq=`。

**主流程**

1. `initDeepLink()` 读取参数，`openRunById()` 判断 target 为 workflow。
2. 打开 Workflow 详情，按 `stepId` 计算高亮节点。
3. 加载成功后 URL 归一为 `?runId=`。
4. 自动刷新按 `activeView === 'wfDetail'` 执行，不按 `stepId` 误判为 OP 详情。

**异常流程**

- `stepId` 不属于该 Run：回退到最新 step 高亮。
- 归一 URL 后整页重载：只恢复 Workflow 详情，不恢复节点高亮（既定取舍）。

### UC-10 不新增开关/接口/字段

**主流程**

1. 复用 `#autoRefresh` 与 `general.poll_interval_ms`。
2. 复用 `/api/runs`、`/api/runs/{runId}`、实时输出接口。
3. 不新增数据库字段或迁移。
4. 不引入 WebSocket / SSE。

## 4. 视图状态关系

```text
list ──点击 Workflow Run──▶ wfDetail ──点击节点──▶ opDetail
  ▲                              ▲                    │
  │                              └── 返回 Workflow ───┘
  └────────────── 返回列表 ────────────────────────────┘

自动刷新：
list      → refreshRuns
wfDetail  → refreshWfRunStatus
opDetail  → 停止；opLive 独立 1s
```
