# 运行历史界面增强 —— 集成测试用例

## 1. 测试范围

- 页面：`resource/ui/index.html`、`resource/ui/workflow-canvas.js`。
- 后端：现有 Rust 服务，不新增接口。
- 自动化目录：`tests/ui/test_refresh_layers.py`，复用 `tests/ui/conftest.py`。
- 覆盖：列表保页码与行级 diff、Workflow 详情分层刷新、OP 实时轮询边界、URL 同步、刷新入口显隐。

## 2. 公共前置与工具

### 2.1 后端与页面

- 每个用例独立后端进程、独立 `run_dir` 与端口（`conftest.py` 已有机制）。
- 通过 `ctx.api('/api/settings', 'PUT', {'general': {'poll_interval_ms': '400'}})` 缩短轮询间隔；页面加载后等待定时器建立。
- 通过 `db_inject()` 或直接 `sqlite3` 修改 `job_runs` / `step_records` 状态。

### 2.2 建议的测试辅助

```python
def set_run_status(server, run_id, status, started=None, finished=None, duration=None):
    # UPDATE job_runs SET status=?, updated_at_ms=? ...

def set_step_status(server, run_id, status, step_id='st_op'):
    # UPDATE step_records SET status=?, ... WHERE run_id=? AND step_id=?

def tag_element(page, selector, key):
    # el[key] = true; 返回引用，后续用 same_node 判断是否被替换

def wait_badge(page, selector, text):
    # expect(locator).to_contain_text(text)
```

### 2.3 判定原则

- “DOM 未重建”用元素 JS 引用身份判断，不用文本或截图。
- “页码保持”同时断言 `#pageInfo` 文本和当前页行数。
- “未打断复制”用 `window.getSelection().toString()` 判断。
- “只请求当前 Run”用 Playwright `page.on('request')` 记录 URL，精确匹配 `/api/runs` 与 `/api/runs/{id}`。

## 3. 用例清单

| 编号 | 名称 | 优先级 | 对应验收 |
| --- | --- | --- | --- |
| TC-RL-01 | 第 2 页自动刷新保持页码 | P0 | 1 |
| TC-RL-02 | 第 2 页手动刷新保持页码 | P0 | 1 |
| TC-RL-03 | 仅状态变化不重建行、不打断复制 | P0 | 2 |
| TC-RL-04 | 新增 Run 整页重建但保持页码 | P0 | 3 |
| TC-RL-05 | 页码越界收敛到最后一页 | P1 | 3 |
| TC-RL-06 | 筛选变化回第 1 页 | P1 | 4 |
| TC-WF-01 | Workflow 自动刷新只请求当前 Run | P0 | 7 |
| TC-WF-02 | 头部与节点状态 diff，不重绘画布 | P0 | 5、6 |
| TC-WF-03 | 节点状态未变时 DOM 不动 | P1 | 6 |
| TC-WF-04 | Run 不存在只提示一次并保留页面 | P1 | 6（异常） |
| TC-URL-01 | 列表点击 Workflow 名称写入 `?runId=` | P0 | 8 |
| TC-URL-02 | OP 返回 Workflow 恢复 `?runId=`，返回列表清空 | P0 | 9 |
| TC-URL-03 | Workflow 深链带 `stepId` 不被误判 | P1 | 8、9 |
| TC-OP-01 | OP 详情不产生列表请求，实时轮询独立 | P0 | 10 |
| TC-UI-01 | 三个视图刷新入口显隐 | P1 | 11 |
| TC-UI-02 | 不新增开关/配置/接口/字段 | P1 | 12 |
| TC-UI-03 | 无右侧面板现状不被改变 | P2 | 6（现状校正） |

## 4. 用例详述

### TC-RL-01 第 2 页自动刷新保持页码

**前置**

- 注入 `tests/fixtures/tc_r1/seed.sql`，共 11 条 Run；`pageSize` 默认 10，总页数 2。
- `poll_interval_ms=400`，页面加载完成，初始断言 `#pageInfo == '1 / 2'`。

**步骤**

1. 点击 `#nextPage`，断言 `#pageInfo == '2 / 2'`，当前页 1 行。
2. 取当前行 `data-run-id`，记录该行元素引用。
3. 直接更新该 Run 的 `job_runs.status` 为 `failed`，`updated_at_ms=now`。
4. 等待该行 `.badge-failed` 出现（≤5s）。

**期望**

- `#pageInfo` 仍为 `2 / 2`。
- 当前页仍只有 1 行。
- 行元素引用未变（`window.__rowProbe === row`）。
- 结果单元格文本包含“失败”，失败节点按后端返回显示。
- 没有请求页面回到第 1 页。

### TC-RL-02 第 2 页手动刷新保持页码

**前置**

- 同 TC-RL-01，关闭自动刷新（点击 `#autoRefresh`）。

**步骤**

1. 切到第 2 页。
2. 更新当前页 Run 状态为 `success`。
3. 点击 `#manualRefreshBtn`。
4. 等待 `.badge-success`。

**期望**

- `#pageInfo` 仍为 `2 / 2`。
- 状态更新，页码不变。
- `#lastUpdated` 更新。

### TC-RL-03 仅状态变化不重建行、不打断复制

**前置**

- 列表第 1 页，自动刷新开。

**步骤**

1. 取第一行元素引用并打标：`row.__probe = 1`。
2. 在该行“工作区”单元格选中文本：`window.getSelection().selectAllChildren(td)`。
3. 记录选中文本。
4. 更新该 Run 的 `status` 为 `failed`。
5. 等待 `.badge-failed`。

**期望**

- `row.__probe === 1`，即该行未被替换。
- 该行名称、Target、工作区、触发方式、创建时间文本不变。
- `window.getSelection().toString()` 仍等于步骤 3 的文本。
- 表格 `<tbody>` 引用未变，`#pageInfo` 未变。

### TC-RL-04 新增 Run 整页重建但保持页码

**前置**

- 11 条 Run，当前第 2 页。

**步骤**

1. 记录当前行元素引用。
2. 向 `job_runs` 插入一条新的 `success` Run（`created_at_ms=now`）。
3. 等待 `#totalCount` 包含“共 12 条”。
4. 断言 `#pageInfo == '2 / 2'`。

**期望**

- 当前页码仍为 2。
- 第 2 页行数为 2。
- 旧行元素被替换（整页重建），这是结构变化允许的行为。
- 新 Run 出现在第 1 页，不在当前页。

### TC-RL-05 页码越界收敛到最后一页

**前置**

- 11 条 Run，当前第 2 页。
- 当前第 2 页只有 1 条。

**步骤**

1. 删除第 2 页的 Run（或删除任意 1 条使总数变 10）。
2. 等待 `#totalCount` 变为“共 10 条”。

**期望**

- `#pageInfo == '1 / 1'`。
- 当前页显示 10 行。
- 不出现空白页。

### TC-RL-06 筛选变化回第 1 页

**前置**

- 当前第 2 页。

**步骤**

1. 在 `#searchInput` 输入 `deploy` 并触发 `input`。

**期望**

- `#pageInfo == '1 / 1'`（按结果条数）。
- 结果只含名称/Target 匹配 `deploy` 的行。
- 清空搜索后仍从第 1 页开始。

### TC-WF-01 Workflow 自动刷新只请求当前 Run

**前置**

- `history_seed` 数据，打开 `index.html?runId=r02`，等待 `#view-wf-detail.active`。
- 自动刷新开，间隔 400ms。

**步骤**

1. 清空请求记录。
2. 等待 1.2s（至少 2 个 tick）。

**期望**

- 存在 `GET /api/runs/r02` 请求。
- 不存在精确的 `GET /api/runs` 列表请求（URL path 等于 `/api/runs`）。
- 不存在新的 `/api/workflows/{id}` 请求。

### TC-WF-02 头部与节点状态 diff，不重绘画布

**前置**

- 使用 `history_seed`，先执行 `UPDATE step_records SET step_id='n-op' WHERE run_id='r07' AND step_id='st_op'`，让步骤 ID 与 Workflow 节点 ID 对齐。
- 打开 `index.html?runId=r07&stepId=n-op&activationSeq=1&retrySeq=1`（Run `waiting`，step `waiting`）。
- 等待画布节点 `[data-node="n-op"]`。
- 设置 `.exec-dag-scroll.scrollLeft=80`。
- 给画布节点打标：`node.__probe = 1`；记录节点 class 与 `.exec-dag-scroll` 引用。

**步骤**

1. 更新 `job_runs.status='running'`、`started_at_ms=now`；更新 `step_records.status='running'`、`started_at_ms=now`。
2. 等待 `#wfInfoStatus` 包含“运行中”，节点 `.st-running`。
3. 断言节点引用、滚动位置、`.selected` class 保留。
4. 再更新 `job_runs.status='success'`、`finished_at_ms=now`、`duration_ms=1000`；`step_records.status='success'`。
5. 等待 `#wfInfoStatus` 包含“成功”，节点 `.st-success`，`#wfHeadActions` 出现“重试/重跑”。

**期望**

- 节点元素始终是同一个 JS 对象（未 `renderExecCanvas`）。
- `.exec-dag-scroll.scrollLeft` 仍为 80。
- `#execCanvas` 子节点数量不变；`n-op` 的 `left/top/width` 不变。
- 头部状态、耗时、结束时间、按钮在状态变化后更新。
- `end` 节点在 Run 成功后变为 `.st-success`。
- 入边虚线随目标节点状态变化，但边路径 `d` 不变。

### TC-WF-03 节点状态未变时 DOM 不动

**前置**

- 打开一个终态 Workflow 详情（如 `r00`）。
- 给所有 `.dag-node` 打标并记录 `outerHTML`。

**步骤**

1. 记录请求。
2. 等待 1 个 tick（不修改数据库）。

**期望**

- 所有节点 `outerHTML` 完全一致。
- 节点元素引用全部一致。
- 头部状态、耗时、按钮 HTML 不变。
- 仍会发一次 `/api/runs/r00`（状态检查请求允许）。

### TC-WF-04 Run 不存在只提示一次并保留页面

**前置**

- 打开 `?runId=r02`，等待详情。

**步骤**

1. 监听 `dialog`，记录消息。
2. 删除 `job_runs` 中 `r02` 及对应 `step_records`。
3. 等待 1.5s（多个 tick）。

**期望**

- 只出现 1 次“运行记录不存在”提示。
- `#view-wf-detail` 仍为 active。
- URL 未被清空，未跳回列表。
- 后续 tick 不再弹窗。

### TC-URL-01 列表点击 Workflow 名称写入 `?runId=`

**前置**

- 列表存在 Workflow Run `run-r00`，名称链接 `href=index.html?runId=r00`。

**步骤**

1. 点击 `run-r00` 的 `a.run-name`。
2. 等待 `#view-wf-detail.active`。

**期望**

- `page.url` 包含 `runId=r00`。
- `page.url` 不包含 `stepId`、`activationSeq`、`retrySeq`。
- 地址栏与点击前 `href` 的 query 一致。

### TC-URL-02 OP 返回 Workflow 恢复 `?runId=`，返回列表清空

**前置**

- 使用 `history_seed`，先执行 `UPDATE step_records SET step_id='n-op' WHERE run_id='r07' AND step_id='st_op'`。
- 打开 `?runId=r07`，等待详情；节点 `n-op` 有记录，可点击。

**步骤**

1. 点击节点 `[data-node="n-op"]`，等待 `#view-op-detail.active`。
2. 断言 URL 含 `stepId`。
3. 点击 `#opBackBtn`，等待 `#view-wf-detail.active`。
4. 断言 URL 为 `?runId=r07`，不含 `stepId/activationSeq/retrySeq`。
5. 点击 Workflow 返回按钮（`.back-link`），等待列表。
6. 断言 URL 无 `runId/stepId/activationSeq/retrySeq`。

**期望**

- 步骤 2/4/6 的 URL 形态符合预期。
- 返回 Workflow 后自动刷新恢复，节点状态为最新。

### TC-URL-03 Workflow 深链带 `stepId` 不被误判

**前置**

- 使用 `history_seed`，先执行 `UPDATE step_records SET step_id='n-op' WHERE run_id='r07' AND step_id='st_op'`。

**步骤**

1. 打开 `index.html?runId=r07&stepId=n-op&activationSeq=1&retrySeq=1`。
2. 等待 `#view-wf-detail.active`。
3. 断言 `#view-op-detail` 未激活。
4. 断言 URL 归一为 `?runId=r07`，不含 `stepId`。
5. 等待 1 个 tick，断言仍为 Workflow 详情，仍只请求 `/api/runs/r07`。

**期望**

- 不因 `stepId` 进入 OP 详情。
- 高亮节点 `n-op` 在本次会话内保留。

### TC-OP-01 OP 详情不产生列表请求，实时轮询独立

**前置**

- 使用 `history_seed`，插入一条运行中的虚拟 OP Run `vop-run`（`status='running'`，`target='op'`，指向 `history_seed['op']`），并插入对应 `step_records`：`step_id='st_op'`、`activation_seq=1`、`retry_seq=1`、`status='running'`。
- 打开 OP 详情 `?runId=vop-run&stepId=st_op&activationSeq=1&retrySeq=1`。
- 自动刷新开。

**步骤**

1. 清空请求记录。
2. 等待 1.5s。

**期望**

- 不存在精确的 `GET /api/runs` 列表请求。
- 存在 `/api/runs/vop-run/steps/st_op/output` 实时轮询请求。
- 可以存在 `/api/runs/vop-run`（终态刷新）。
- `#autoRefresh` 与 `#wfAutoRefresh` 均不可见。
- 关闭自动刷新后重新进入该运行中的 OP，仍存在实时输出请求，证明不受开关影响。

### TC-UI-01 三个视图刷新入口显隐

**步骤与期望**

1. 列表：`#autoRefresh` 可见，`#manualRefreshBtn` 可见。
2. Workflow 详情：`#wfAutoRefresh` 可见，`#autoRefresh` 不可见，`#manualRefreshBtn` 不可见。
3. OP 详情：`#autoRefresh`、`#wfAutoRefresh`、`#manualRefreshBtn` 均不可见。
4. 在 Workflow 详情点击 `#wfAutoRefresh` 关闭，返回列表，断言 `#autoRefresh` 文案为“自动刷新: 关”。
5. 再次点击列表 `#autoRefresh` 开启，进入 Workflow 详情，断言 `#wfAutoRefresh` 文案为“自动刷新: 开”。

### TC-UI-02 不新增开关/配置/接口/字段

**步骤**

1. 检查 `index.html` 中自动刷新逻辑只有一个布尔状态 `autoRefreshOn`，没有第二个独立配置。
2. 检查 `/api/settings` 请求中没有新增 `poll_*` 字段。
3. 检查本次改动没有新增后端路由、数据库字段或迁移文件。
4. 检查没有引入 WebSocket/SSE。

**期望**

- 全部满足；`#wfAutoRefresh` 只是同一开关的视图入口。

### TC-UI-03 无右侧面板现状不被改变

**前置**

- 使用 `history_seed`，先执行 `UPDATE step_records SET step_id='n-op' WHERE run_id='r07' AND step_id='st_op'`。
- 打开 Workflow 详情 `?runId=r07`。

**步骤**

1. 断言 `#view-wf-detail .node-panel` 数量为 0。
2. 点击节点 `[data-node="n-op"]`，断言进入 OP 详情。
3. 点击 `#opBackBtn` 返回 Workflow 详情。

**期望**

- 不新增右侧面板；节点下钻行为不变。
- 本用例用于确认 proposal 中“右侧面板”子项按现状校正处理，若后续新增面板需另立需求并补充用例。

## 5. 回归用例

| 编号 | 内容 | 命令/范围 |
| --- | --- | --- |
| RG-01 | 列表筛选、分页、导出 | `pytest tests/ui/test_runs.py` |
| RG-02 | 运行历史深链、Workflow 画布、OP 详情布局 | `pytest tests/ui/test_history.py` |
| RG-03 | 执行详情画布、节点下钻 | `pytest tests/ui/test_exec.py` |
| RG-04 | OP 实时输出 | `pytest tests/ui/test_live_output.py` |
| RG-05 | 真实后端实时输出 | `pytest tests/ui/test_live_output_real.py` |
| RG-06 | Rust 单元/集成 | `cargo test` |

## 6. 通过标准

- 新增 `test_refresh_layers.py` 全部通过。
- 上述回归用例全部通过。
- 无新增后端接口、数据库字段、迁移。
- 浏览器控制台无未捕获异常；自动刷新失败不产生连续弹窗。
