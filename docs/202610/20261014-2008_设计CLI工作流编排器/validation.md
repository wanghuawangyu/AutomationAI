# 文档校验记录

## 2026-12-07 增量补充：共享侧边栏、按页加载、列表/详情分层

### 校验范围

- `proposal-01-界面设计.md` §21 补充节、§19.7 历史口径
- `proposal-02-后端设计.md` §3.7 补充节
- `proposal-02-后端crud-01client管理.md` §3.1.9
- `proposal-02-后端crud-02op管理.md` §3.2.9
- `proposal-02-后端crud-03workflow管理.md` §3.3.12
- `proposal-02-后端crud-04job管理.md` §3.4.13
- `proposal-02-后端crud-05运行历史.md` §3.5.11
- `proposal-02-后端crud-06配置管理.md` §3.7
- `tasks.md` T11.1–T11.12

### 五维结论

| 维度 | 结论 | 说明 |
|-|-|-|
| 完整性 | 通过 | 侧边栏、页面加载、OP/Workflow/Job 列表轻量、详情全量、懒加载、验收、任务均有落点 |
| 一致性 | 通过 | `proposal-01` 的交互口径与 `proposal-02`、crud-02/03/04 的字段口径一致；Client 不拆分在三处一致 |
| 无矛盾 | 通过（有历史口径标注） | §19.7 原“详情来自列表、无需新增 API”仍在，但 §21 开头已明确“以本节为准，原文仅作历史记录” |
| 无越界 | 通过 | 未改运行历史/配置接口，未改表结构，未新增接口路径，未改 Client 列表接口 |
| 不倒退 | 通过 | T1–T10 既有任务未改；T11 全部为本次新增任务，状态为“待做” |

### 逐项对照

| 需求 | proposal 落点 | 设计/接口落点 | 任务落点 | 结论 |
|-|-|-|-|-|
| 侧边栏统一 | §21.1 | `proposal-02` §3.7（前端资源约束） | T11.1 | 完整 |
| Client 页只加载一次 clients | §21.2 | crud-01 §3.1.9（接口不拆分） | T11.2、T11.6 | 完整 |
| OP 页只加载一次 ops | §21.2、§21.4 | crud-02 §3.2.9 | T11.3、T11.7 | 完整 |
| Workflow 页只加载一次 workflows | §21.2、§21.4 | crud-03 §3.3.12 | T11.4、T11.8 | 完整 |
| Job 页只加载一次 jobs | §21.2、§21.4 | crud-04 §3.4.13 | T11.5、T11.9 | 完整 |
| OP 列表轻量 / 详情全量 | §21.3 | crud-02 §3.2.9 | T11.3 | 完整 |
| Workflow 列表轻量 / 详情全量 | §21.3 | crud-03 §3.3.12 | T11.4 | 完整 |
| Job 列表轻量 / 详情全量 | §21.3 | crud-04 §3.4.13 | T11.5 | 完整 |
| Job `targetName` 后端返回 | §21.5 | crud-04 §3.4.13 | T11.5 | 完整 |
| `needsUpdate` 轻量化 | §21.5 | `proposal-02` §3.7、crud-03 §3.3.12、crud-04 §3.4.13 | T11.4、T11.5 | 完整 |
| 运行历史整行点击 / Workflow 执行详情 OP 名称 | §21.4 | `index.html` `openRunById` / `openWfDetail` | T11.12 | 完整 |
| 验收口径 | §21.5 | - | T11.10、T11.11 | 完整 |

### 发现与修复

1. **`proposal-02-后端crud-06配置管理.md` 补充节缺少接续编号。**
   - 处理：改为 `### 3.7 [新增] 本次不涉及`，与文件内 3.1–3.6 连续。
   - 复检：通过。

2. **§19.7 旧口径与本次“按对象取详情”冲突。**
   - 处理：保留原文，在 §21 开头显式标注“以本节为准，原文仅作历史记录”；未覆盖历史内容。
   - 复检：通过。

3. **Client 是否拆分存在范围歧义。**
   - 处理：阶段二已确认“只修加载次数”；`proposal-01` §21.3、crud-01 §3.1.9、`proposal-02` §3.7 三处统一写明 Client 不拆分。
   - 复检：通过。

### 复检记录

- 第 1 轮：发现 crud-06 补充节编号缺失 → 已修复。
- 第 2 轮：复核 §21、§3.7、crud-01/02/03/04/05/06、tasks T11 的术语与字段名，未发现新矛盾。
- 第 3 轮：复核“不越界”和“不倒退”，未发现运行历史/配置接口被改写，未发现既有任务被标为待做。

### 结论

- 阻断项：0。
- 建议项：0（编号问题已在第 1 轮修复）。
- 待确认项：0。
- 本次文档增量可作为阶段六实现依据；`tasks.md` T11.1–T11.12 已具备可执行验收口径。

## 2026-12-07 阶段六实现与阶段七代码审查

### 实现落点

| 模块 | 实现 | 结论 |
|-|-|-|
| 共享侧边栏 | 新增 `resource/ui/sidebar.css`、`sidebar.js`；6 页改为 `#app-sidebar[data-page]` 挂载点 | 完成 |
| 全局预热 | `api.js` 删除 `__preheat()`；新增 `__listLoaded`、`__once`、`ensure*`、`ensure*Detail` | 完成 |
| OP 列表 | `repo::list_ops_summary` 只投影列表字段；保留 `inputs/outputs`，不含 `content/workspace/interactive/createdAtMs` | 完成 |
| Workflow 列表 | `repo::list_workflows_summary` 只投影计数与状态；`wf_needs_update_light` 只查版本/存在性 | 完成 |
| Job 列表 | `repo::list_jobs_summary` 不投影 `inputs`；`job_target_name` 返回 `targetName`；`job_needs_update` 轻量查询 | 完成 |
| OP/Workflow/Job 页 | 首屏只请求自身列表；详情、编辑、执行、复制按对象取详情 | 完成 |
| 运行历史 | 保留页面自身请求；补充整行点击打开详情、Workflow 执行详情按需加载 OP 名称 | 完成（T11.12） |

### 代码审查

- 后端：轻型列表均为独立 repository 函数，没有“查全量再丢字段”；`needsUpdate` 不再构造完整 Workflow；删除的 `list_ops/list_workflows/node_count/wf_needs_update` 已无调用。
- 前端：`ensure*` 使用 `__once` 并发去重；详情对象 upsert 后保留在缓存；`HistoryTabs.mount` 仍以真实 `.detail-panel` 为 host；Workflow/Job 编辑器打开前完成引用数据加载。
- 无新增接口路径、无表结构变更、未改 Client 列表/详情口径、未扩散 600px 编辑容器改动。

### 验证记录

| 范围 | 命令 | 结果 |
|-|-|-|
| 后端编译 | `cargo check` | 通过；21 条为项目既有 warning，新增代码无新增 dead_code |
| 后端测试构建 | `cargo build` | 通过 |
| OP/Workflow/Job 页面 | `pytest tests/ui/test_op.py tests/ui/test_workflow.py tests/ui/test_job.py -q` | 14 passed |
| Client/配置/错误/编码 | `pytest tests/ui/test_client.py tests/ui/test_client_binding.py tests/ui/test_config.py tests/ui/test_errors.py tests/ui/test_encoding.py -q` | 26 passed |
| 历史/运行/工作区 | `pytest tests/ui/test_history.py tests/ui/test_runs.py tests/ui/test_workspace.py -q` | 23 passed |
| 执行链路 | `pytest tests/ui/test_exec.py -q` | 12 passed |
| 重跑/终止/重试 | `pytest tests/ui/test_x5.py -q` | 32 passed |
| 新增增量用例 | `pytest tests/ui/test_lazy_loading.py -q` | 5 passed（侧边栏一致性、首屏请求次数、列表/详情字段、OP 懒加载、Job 编辑器引用加载） |
| 前端语法 | `node --check`（`api.js`、`sidebar.js`、6 页内联脚本） | 通过 |

合计：112 个 UI 用例通过（14 + 26 + 23 + 12 + 32 + 5）。

### 本轮发现与修复

1. **Workflow 编辑器缺少 Client 列表。** 节点详情面板的 Client 下拉为空；已在打开编辑器和行内详情时并行 `ensureClients()`。
2. **运行历史行点击未打开详情。** 只有名称链接可导航；已将整行设为可点击，操作列阻止冒泡，并抽出 `openRunById` 供深链与行点击共用。
3. **Workflow 执行详情节点标题显示“OP 已删除”。** 移除预热后 `OP_BY_ID` 为空；已在 `openWfDetail` 中并行 `ensureOps()`，仅在打开执行详情时补 OP 名称。
4. **旧用例依赖同步详情。** 行内展开改为异步后，OP/Workflow/Job/历史用例补充等待详情内容；属于契约变化后的用例适配，未放宽断言。
5. **旧用例依赖列表全量字段。** Workflow 节点数、OP/Workflow 的 `workspace/content` 改为从详情接口读取；新增用例明确断言列表不含重字段。

### 结论

- 阻断项：0。
- 建议项：0。
- 待确认项：0。
- 阶段六实现与阶段七审查通过；`tasks.md` T11.1–T11.12 已按验证结果回写为“已完成”。

---

## 2026-12-07 追加：删除引用完整性 + Job 启用列口径

### 校验范围

- `proposal-02-后端设计.md` §3.8
- `proposal-02-后端crud-02op管理.md` §3.2.10
- `proposal-02-后端crud-03workflow管理.md` §3.3.13
- `proposal-02-后端crud-04job管理.md` §3.4.14、§3.4.15
- `proposal-01-界面设计.md` §21.7
- `tasks.md` T12.1–T12.6、T13.1–T13.4
- `tests/集成测试用例.md` TC-R1–TC-R4
- `src/tests/repo/UT-op.md`、`UT-workflow.md` 补充节

### 五维结论

| 维度 | 结论 | 说明 |
|-|-|-|
| 完整性 | 通过 | OP 的 Workflow / Job 两类引用、Workflow 的 Job 引用均有设计、实现、错误码、测试与任务落点 |
| 一致性 | 通过 | 后端设计 §3.8 与 crud-02/03/04 的 409 口径一致；手动 Job 启用列在 `proposal-01` §21.7 与 crud-04 §3.4.15 一致 |
| 无矛盾 | 通过 | 原 3.2.5 / 3.3.5 的“被引用拒绝删除”保留，新增节只补充实现位置、消息与“仍可修改” |
| 无越界 | 通过 | 未新增接口、未改表结构、未改调度器；`enabled` 字段与 API 契约不变，仅改 Job 页展示与入口 |
| 不倒退 | 通过 | 定时 Job 启停、Job 删除、Workflow 节点级联删除、既有 116 条 UI 用例均通过 |

### 逐项对照

| 需求 | 设计落点 | 实现落点 | 测试落点 | 结论 |
|-|-|-|-|-|
| OP 被 Workflow 节点引用时禁止删除 | crud-02 §3.2.10 | `repo::delete_op` + `workflow_nodes.op_id` 查询 | `ut_002`、TC-R1 | 完整 |
| OP 被 Job 引用时禁止删除 | crud-02 §3.2.10 | `repo::delete_op` + `jobs_referencing("op", id)` | `ut_003`、TC-R2 | 完整 |
| Workflow 被 Job 引用时禁止删除 | crud-03 §3.3.13 | `repo::delete_workflow` + `jobs_referencing("workflow", id)` | `ut_002`、TC-R3 | 完整 |
| 被引用对象仍可修改 | §3.8、crud-02/03 | PUT 路径不加引用锁 | TC-R1、TC-R3 | 完整 |
| 引用查询失败不得放行删除 | §3.8 | `jobs_referencing` 返回 `Result`；失败映射 `DeleteError::Db` → 500 | 代码审查 | 完整 |
| 409 消息列出引用方并说明仅可修改 | §3.8 | API `OP_REFERENCED` / `WORKFLOW_REFERENCED` message | TC-R1–TC-R3 | 完整 |
| 手动 Job 启用列显示 `-`、无启停按钮 | §21.7 | `job.html` 列表按 `trigger.kind` 分流 | `test_tc_j1_job_lifecycle` | 完整 |
| 定时 Job 启用列与详情状态保持 | §21.7 | 定时分支保留原 badge / toggle | `test_tc_j3_enable_disable` | 完整 |
| 手动 Job 详情状态显示 `-` | §21.7 | `job.html` 详情 `enabledText` | `test_tc_j1_job_lifecycle` | 完整 |

### 验证记录

| 范围 | 命令 | 结果 |
|-|-|-|
| 后端编译 | `cargo build` | 通过 |
| 后端全量单测 | `cargo test` | 113 passed |
| OP 删除引用约束 | `cargo test delete_op` | 3 passed |
| Workflow 删除引用约束 | `cargo test delete_workflow` | 2 passed |
| 引用完整性 API | `pytest tests/ui/test_reference_integrity.py -q` | 4 passed |
| Job 页面（含手动/定时启停） | `pytest tests/ui/test_job.py -q` | 3 passed |
| 完整 UI 回归 | `pytest tests/ui -q` | 116 passed，exit 0（随后手动 Job 保存的 `enabled` 归一为 `true`，已复跑 `test_job.py` 3 passed） |
| Job 页内联 JS | `node --check`（提取 `job.html` 内联脚本） | 通过 |
| 部署与健康检查 | `.build\release.ps1` + `GET /api/system/version` | 部署成功，`http://127.0.0.1:7878`，version=0.1.0 |
| 部署页面校验 | 请求 `/job.html` | 200，包含手动任务启用列提示 |

### 本轮发现与处理

1. **原删除校验只存在于 API handler。** 已下沉到 `repo::delete_op` / `delete_workflow`，并新增 `jobs_referencing` 统一解析 Job.target；API 只做错误映射，避免未来调用方绕过。
2. **Job 引用查询原用完整 `list_jobs`。** 改为轻量 `jobs_referencing`，只读 `name/target`，不再为一次删除检查构造 `targetName`、`needsUpdate`。
3. **引用查询失败可能被当成“无引用”。** 新函数返回 `Result`，失败映射为 500，禁止静默放行。
4. **手动 Job 仍展示启用/禁用。** 已按 `trigger.kind` 分流：手动显示灰色 `-`、隐藏按钮；详情状态同步；`toggleJob` 增加手动守卫。
5. **测试契约更新。** Job 生命周期用例改为断言手动行 `-` 且无启停按钮；新增 4 条引用完整性 API 用例；原定时 Job 启停用例保持不变。

### 结论

- 阻断项：0。
- 建议项：0。
- 待确认项：0。
- T12、T13 实现与文档一致；未执行 `git commit` / `git push`。

### 2026-12-07 修正：手动 Job 操作按钮改为置灰占位

- 背景：手动 Job 隐藏启停按钮会导致操作列按钮数量与定时 Job 不一致，列宽和按钮位置漂移，存在误点风险。
- 修正：手动 Job 保留一个 `disabled` 占位启停按钮，带“手动任务无启用/停用概念”提示；列表“是否启用”与详情状态继续显示灰色 `-`。
- 用例：`test_job.py` 改为断言占位按钮存在、文字为“禁用”、处于 disabled 状态，且不存在可点击的“启用”按钮。
- 验证：`pytest tests/ui/test_job.py -q` 3 passed；完整 `pytest tests/ui -q` 116 passed，exit 0；`node --check` 通过。
- 文档：proposal-01 §21.7 追加修正说明；tasks.md 追加 T13.5。


### 2026-12-07 修正：OP 详情按需加载点击范围与静态缓存

- 现象：用户反馈 `GET /api/ops` 已返回入参，但界面看不到入参；点击单个 OP 时没有 `GET /api/ops/{opId}`，正文不渲染。
- 根因：OP 列表只有名称单元格带 `data-action=toggle-detail`，整行没有点击兜底；点击类型/超时/描述等区域不会触发展开，因此既没有详情请求，也看不到入参和正文。列表摘要保留 `inputs/outputs`、不返回 `content/workspace` 是 §3.7 的既定分层，不是字段丢失。
- 修正：行上增加 `data-op-id`；点击行内非操作区域时复用名称单元格的 `toggleDetail`；`toggleDetail` 支持直接接收 `opId`，不再只依赖 `OP_DATA[name]`；静态资源响应增加 `Cache-Control: no-store, no-cache, must-revalidate`。
- 验证：`pytest tests/ui/test_lazy_loading.py -q` 7 passed；`pytest tests/ui/test_lazy_loading.py tests/ui/test_op.py tests/ui/test_job.py tests/ui/test_reference_integrity.py -q` 19 passed；`node --check` 通过；`.build\release.ps1` 发布成功，`http://127.0.0.1:7878` version=0.1.0。
- 部署实测：`GET /op.html` 返回 200 且 `Cache-Control` 含 `no-store`；Playwright 点击 `test-input-args` 行的**描述列**，发出 `GET /api/ops/60f4823f5b01f82183e0d64a75b549a8`，详情面板出现“入参 / name (string)”“出参 / out_1 (string)”“正文 / out_1 = name print(name)”。
- 缺口：完整 `pytest tests/ui -q` 本轮执行超过 15 分钟未跑完，未取得最终汇总；已用 OP/Job/引用完整性/按需加载定向回归覆盖本次改动。
- 文档：proposal-01 §9.7 追加点击范围与缓存说明；tasks.md 追加 T14。

### 2026-12-07 补充：Workflow 只读节点详情展示 Client 名称

- 设计依据：proposal-01 §19.3 要求 Workflow 行内只读画布点击节点后，右侧面板展示 OP 名称/版本/Client/节点参数/重试策略；§21.4 明确 Workflow 展开请求包含 `GET /api/clients`。
- 实现：`showDcNode()` 使用节点 `clientId` 从 `CLIENT_BY_ID` 解析 Client 名称，在“OP / 版本”之后展示 `Client：<名称>`；未配置显示 `-`，Client 已删除显示 `(已删除)`。
- 用例：`test_tc_w4c_workflow_detail_node_shows_client` 创建带 `Claude Code` Client 的 Workflow，展开画布并点击 OP 节点，断言右侧出现 `Client：` 与 `Claude Code`。
- 验证：新增用例 1 passed；`pytest tests/ui/test_workflow.py -q` 7 passed；`node --check` 通过；`.build\release.ps1` 发布成功，`http://127.0.0.1:7878` version=0.1.0。
- 部署实测：Workflow `echo-chiness` 的 `pwsh-echo` 节点，点击后右侧显示 `OP：pwsh-echo / 版本：v1 / Client：pwsh`；页面加载时观察到 `GET /api/clients`，该请求已有实际展示用途。
- 缺口：本轮未跑完整 `pytest tests/ui -q`，仅跑 Workflow UI 全量 7 条及相关改动用例；未执行 `git commit` / `git push`。

### 2026-12-07 补充：运行历史列表批量返回 canRetry

- 背景：运行历史首屏对每个 Run 调 `GET /api/runs/{runId}/can-retry`，20 条 Run 会产生 20 个额外请求。
- 实现：`GET /api/runs` 一次加载 Run 列表、Workflow 摘要与 Job 摘要，用 `can_retry_check_with` 按同一套五条件批量计算，每个 Run 附加 `canRetry` 与 `canRetryReason`；单对象 `GET /api/runs/{runId}/can-retry` 保留。前端 `canRetryInfo()` 优先使用列表字段，缺失时才回退单对象接口。
- 语义：列表字段与单对象接口共用同一判断函数；`needsUpdate`、版本一致、存在失败/超时 step 等条件不变；字段为响应计算字段，不落库。
- 验证：`cargo test` 113 passed；`pytest tests/ui/test_runs.py -q` 5 passed；`pytest tests/ui/test_x5.py -q` 32 passed；`pytest tests/ui/test_errors.py::test_tc_e3d_retry_after_timeout` passed；`node --check` 通过。
- 部署实测：`GET /api/runs` 返回 20 条，均含 `canRetry`/`canRetryReason`，其中 2 条失败 Workflow Run 为 true；运行历史页加载仅请求一次 `/api/runs`，未出现任何 `/can-retry` 请求；页面存在 1 个可用“重试”按钮、10 个置灰“重试”按钮。
- 发布：`.build\release.ps1` 成功，`http://127.0.0.1:7878` version=0.1.0。
- 缺口：本轮未跑完整 `pytest tests/ui -q`；未执行 `git commit` / `git push`。

### 2026-12-07 补充：管理页执行历史与运行历史视觉统一

- 改动：三个管理页执行历史“查看”改为 `btn btn-sm` 按钮形态，仍保留原生 `<a href>`；`history-tabs.js` 注入结果徽标样式，补齐 OP / Workflow 页缺失的 `.badge-*` 颜色；运行历史名称改为正文色、500 字重并保留链接，名称右侧补 Job 快照版本 `v{jobVersion}`；手动 Job 的“是否启用”列表与详情由长横杠 `-` 改为短横杠 `-`。
- 验证：`pytest tests/ui/test_history.py tests/ui/test_job.py tests/ui/test_op.py tests/ui/test_workflow.py tests/ui/test_runs.py tests/ui/test_lazy_loading.py -q` 38 passed。
- 用例覆盖：三页历史“查看”均为 `<a class="btn btn-sm">` 且 `display:inline-block`；成功色 `rgb(22,163,74)`、失败色 `rgb(220,38,38)`、终止中/超时黄色断言；运行历史名称 `rgb(31,36,48)`、`text-decoration:none`、Job 版本标签 `v1` 且未被名称列裁切；手动 Job 列表与详情状态为 `-`。
- 部署实测：`http://127.0.0.1:7878`，version=0.1.0；实时页面 `echo-chiness-job` 名称右侧显示 `v1`，Job 历史“查看”为按钮，Workflow 历史成功/失败颜色正确，OP 历史失败颜色正确；实时数据无 timeout Run，超时/终止黄色由 `test_history` 固定种子数据验证。
- 缺口：未跑完整 `pytest tests/ui -q`；未执行 `git commit` / `git push`。

### 2026-12-07 修正：Cron 按本机时区解释

- 现象：配置 `0 9 * * *` 等 Cron Job 后不按本机时间运行；代码检查发现 `split_local` 实际按 UTC 取时/分/日/月/周，与 crud-04「时区固定本机时区（Local）」不一致。UTC+8 下 `0 9 * * *` 会落到 17:00，`0 15 * * *` 会落到 23:00。
- 实现：保留纯 UTC 的 `split_utc`；`split_local` 在 Windows 下调用 `kernel32!SystemTimeToTzSpecificLocalTime`，按当前系统时区及目标日期的夏令时规则转换为本地分量；周几按本地年月日重新计算。未新增 Cargo 依赖。
- 兼容：非 Windows 构建退回 UTC；项目部署目标为 Windows。转换失败时也退回 UTC，避免调度器停摆。
- 验证：`cargo test` 115 passed；`cargo build --release` 成功。
- 端到端：复制生产库到临时运行目录，启动临时 release 实例（7879），创建 `7 16 * * *` 的 Cron Job（创建时间 16:05:51），16:07:00 生成 `triggeredBy=schedule` 的 Run 记录；证明按本机 16:07 触发。临时实例与数据已清理，未触碰生产库。
- 缺口：未执行完整 `pytest tests/ui -q`（本次为后端调度语义改动）；未发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。

### 2026-12-07 修正：运行历史仅名称链接进入详情

- 现象：运行历史列表 `<tr>` 绑定了 `onclick="openRunById(...)"` 且带 `cursor:pointer`，点击状态、时间、工作区等任意单元格都会进入执行详情。
- 实现：移除整行 `onclick` 与 `cursor:pointer`；仅保留名称 `<a class="run-name">` 的点击入口；操作列原有的 `stopPropagation()` 兜底一并移除。
- 用例：新增 `test_tc_r1a_only_name_clickable`，将 `openRunById` 替换为 spy，断言点击非名称单元格不触发、行光标不是 `pointer`、点击名称触发一次。
- 验证：`pytest tests/ui/test_runs.py -q` 6 passed；`pytest tests/ui/test_history.py -q` 11 passed。
- 缺口：未跑完整 `pytest tests/ui -q`；未发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。

### 2026-12-07 修正：Cron 解析器替换为 tokio-cron-scheduler

- 现象：原 `cron_matches` / `field_match` 为自维护解析器，仅接受 5 个空白分隔字段，只支持 `*`、数字、`a-b`、`*/n`、逗号列表；月份/星期英文名、`?`、`L`、`W`、`#`、`a-b/n`、6/7 字段等标准/扩展表达式无法识别。API 校验也只检查 5 字段，导致非法表达式可能保存后静默不触发。
- 实现：移除自维护 `cron_matches`、`field_match`、`split_utc`、`split_local`、`civil_from_days`、Windows `SystemTimeToTzSpecificLocalTime` FFI；新增 `normalize_cron`（5 字段补前导秒 `0`，6/7 字段原样）与 `validate_cron`（`tokio_cron_scheduler::Job::new_async_tz(..., chrono::Local, ...)` 解析）。`api/job.rs` 的 `CRON_INVALID` 校验改用同一函数，保证“保存成功即可被调度器解析”。
- 调度：`spawn_scheduler` 改为 `tokio_cron_scheduler::JobScheduler` 驱动；每秒读取 `repo::list_jobs` 对账，按 jobId 注册/移除 `Job`，cron 变化会重新注册；回调内重新读取 Job 并保留 `enabled`、`needsUpdate`、在途 Run、waiting 上限检查。删除 `App.fired` 的分钟去重。
- 兼容：标准 5 字段保持原语义（分 时 日 月 周）；6/7 字段直接交给 crate（秒在最前）。`chrono::Local` 保持设计要求的本机时区。
- 验证：`cargo test` 110 passed；`pytest tests/ui/test_job.py -q` 3 passed；`pytest tests/ui/test_x5.py -q` 32 passed。
- 端到端：临时 debug 实例（7879）创建 `* * * * *` 的 5 字段 Cron Job（18:08:54 创建），18:09:00 生成一条 `triggeredBy=schedule` 的成功 Run；对账比较修复后复验通过。临时实例与目录已清理，生产 7878 未触碰。
- 缺口：未跑完整 `pytest tests/ui -q`；未执行 `cargo build --release` / 发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。
- 风险：crate 的时区偏移在 Job 创建时固化为固定偏移；中国时区无夏令时，当前不受影响；未来部署到有夏令时的时区需按偏移变化重建注册。

### 2026-12-07 依赖栈调整：axum / r2d2 / rust-embed，移除 build.rs

- 背景：按指定技术栈收敛依赖，并去掉仅用于拷 UI 与链接 winsqlite3 的 `build.rs`。
- 依赖：Web `axum 0.7` + `tokio 1` + `tower 0.5` + `tower-http 0.6`；CLI `clap 4`，`status` / `version` 子命令通过 `reqwest 0.13` 调 daemon；数据库 `rusqlite 0.43`（bundled）+ `r2d2 0.8.9` + `r2d2_sqlite 0.38`；调度 `tokio-cron-scheduler 0.15.1`；内嵌资源 `rust-embed 8`；工具类 `uuid`、`zip 0.6`、`rust_xlsxwriter`（用户写的 `rust_xlswriter` 实际 crate 名为 `rust_xlsxwriter`）、`regex`、`lru`、`chrono`、`tempfile`、`walkdir`、`base64`；日志 `log` + `fern`；`windows-service 0.8` 仅在 `cfg(windows)` 下编译。
- 兼容固定：r2d2 0.8.10 的传递依赖 scheduled-thread-pool 0.2.8 会引入 parking_lot 0.13（要求 rustc 1.95），当前工具链 1.89 无法编译；`Cargo.toml` 固定 `r2d2 = "=0.8.9"`，`Cargo.lock` 固定 scheduled-thread-pool 0.2.7。
- 移除 `build.rs`：schema 通过 `rust-embed` 读取 `resource/schema.sql`；包装脚本从 `resource/scripts/*` 内嵌后启动时还原到 exe 同级 `.automation/scripts`；静态 UI 优先磁盘目录，缺失时回退 `resource/ui/*` 内嵌资源，部署不再依赖 build.rs 拷贝。
- 数据库：`App.db` 从 `Mutex<Connection>` 改为 r2d2 连接池；每个连接设置 `busy_timeout=5s` 与 `foreign_keys=ON`，WAL 由 schema 建库时设置一次，避免并发建连同时切换 WAL 导致 `database is locked`。
- 日志：`fern` 同时写 stderr 与 `<run_dir>/logs/ai-automation.log`，启动信息改用 `log::info!`。
- 验证：`cargo test` 110 passed；`cargo build --release` 成功。
- Release 冒烟（临时 7896，`--static` 指向不存在目录）：`status` 返回 `{"status":"running","activeRuns":0}`；`/`、`/api.js`、`/workflow.html` 均 200，字节数分别为 98137 / 24014 / 117879，证明内嵌 UI 回退生效；stderr 中 `ERROR` 计数为 0；新库 `PRAGMA journal_mode=wal`，建表 10 张。
- 缺口：`rust_xlsxwriter`、`lru`、`walkdir`、`tempfile`、`regex` 本轮只入依赖，现有手写 xlsx 生成器尚未替换、部分工具依赖暂无调用点；`windows-service` 尚未实现 install/uninstall/run 子命令。未发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。

### 2026-12-07 依赖版本定点

- 版本约束：`tokio ~1.40`、`clap ~4.5`、`tokio-cron-scheduler ~0.13`、`rust-embed ~8.5`、`rusqlite ~0.31`、`r2d2_sqlite ~0.24`。
- 连带调整：`r2d2_sqlite 0.24` 依赖 `rusqlite ^0.31`（`libsqlite3-sys 0.28`），与 `rusqlite 0.43`（`libsqlite3-sys 0.40`）的 `links = "sqlite3"` 冲突，cargo 无法解析，故 `rusqlite` 同步降到 0.31。
- 锁文件：`tokio 1.40.0`、`clap 4.5.61`、`tokio-cron-scheduler 0.13.0`、`rust-embed 8.5.0`、`rusqlite 0.31.0`、`r2d2_sqlite 0.24.0`、`libsqlite3-sys 0.28.0`；`scheduled-thread-pool` 仍固定 0.2.7（`cargo update` 会把它升到 0.2.8 并带入 parking_lot 0.13，需重新 `--precise 0.2.7`）。
- 说明：`~1.40` / `~4.5` / `~8.5` 在 Cargo 语义下等价于 `>=1.40,<2.0`、`>=4.5,<5.0`、`>=8.5,<9.0`，实际锁版效果来自 `~0.13`（锁 `0.13.x`）。
- 验证：`cargo check` 通过（21 条既有 dead_code 警告，无新增）；`cargo test --offline` 110 passed；`pytest tests/ui/test_job.py` 3 passed（rusqlite 0.31 下服务启动、cron 与 Job CRUD 正常）。
- 环境注意：`libsqlite3-sys 0.28` bundled 依赖 mingw gcc，编译前需 `C:\develop\MSYS64\mingw64\bin` 在 PATH 中，否则 `cc-rs` 报 `Compiler family detection failed`。
- 缺口：完整 `pytest tests/ui` 未跑；未发布到 `C:\develop\ai-automation`。

### 2026-12-07 工具类依赖定点

- 版本约束：`rust_xlsxwriter ~0.78`、`uuid ~1.10`、`zip ~2.4`、`regex ~1.6`、`lru ~0.12`、`fern ~0.6`。
- 锁文件：`rust_xlsxwriter 0.78.0`、`uuid 1.10.0`、`zip 2.4.2`、`regex 1.6.0`、`lru 0.12.5`、`fern 0.6.2`；`regex` 随之降到 `regex-syntax 0.6.29`，`zip` 由 0.6.6 直接跨到 2.4.2。
- 代码适配：`zip 2.x` 的 `zip::write::FileOptions` 变更为带泛型参数的别名，`FileOptions::default()` 无法推断类型；`src/io.rs` 与 `src/tests/io.rs` 改用 `zip::write::SimpleFileOptions::default()`，`compression_method(Deflated)` 语义不变。
- 再次固定 `scheduled-thread-pool 0.2.7`：`cargo update` 会将其升到 0.2.8 并带入 `parking_lot 0.13`（需 rustc 1.95）。
- 验证：`cargo check` 通过；`cargo check --tests` 通过；`cargo test --offline` 110 passed（含 `ut_006_unzip_b64_skips_directory_entries` 的 ZIP 目录条目用例）。
- 缺口：`rust_xlsxwriter`、`lru`、`regex` 暂无调用点；完整 `pytest tests/ui` 未跑；未发布、未提交。

### 2026-12-07 修正：CLI 恢复无子命令调用并支持 --host

- 现象：Clap 改造后 daemon 参数只挂在 `start` 子命令上，`ai-automation.exe --port 7878` / `--host 0.0.0.0` 报 `unexpected argument`；旧版手写解析器不要求子命令，导致现有启动方式失效。
- 实现：`-c/--run-dir`、`--port`、`--host`、`--static` 改为根级全局参数，`start` 子命令保留；无子命令时默认启动 daemon。两种写法均可用：`ai-automation.exe --host 0.0.0.0 --port 7878` 与 `ai-automation.exe start --host 0.0.0.0 --port 7878`。
- 绑定：默认 `--host 127.0.0.1`；`TcpListener::bind((host, port))` 解析地址，启动日志同时打印实际监听地址与 host/port。
- 验证：`ai-automation.exe start --help` 显示 `--host <HOST>`；debug 实例分别以 `start --host 127.0.0.1 --port 7899` 和 `--host 0.0.0.0 --port 7900` 启动，`/api/system/status` 均 200；`cargo test` 110 passed；`cargo build --release` 成功。
- Release 冒烟：`start --host 0.0.0.0 --port 7902` 启动成功，状态接口 200，首页 200（98137 bytes），stderr `ERROR` 计数 0，日志显示 `listening on http://0.0.0.0:7902`。
- 缺口：未发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。

### 2026-12-07 修正：Workflow 执行详情入参/出参统一 OP 样式

- 现象：Workflow 执行详情的入参/出参是两段带表头的普通表格，与 OP 执行详情的 section + 两列 kv 表格不一致；入参区始终展开，长参数列表挤占画布空间。
- 实现：Workflow 入参改为 `.section.is-collapsed` + `section-title-toggle`，默认折叠，点击标题/回车/空格展开；出参改为与 OP 一致的普通 `.section`。两处表格去掉表头，复用 OP 的 `detailKvRows`，统一 180px 参数名列、`mono` 参数名、对象值 JSON 序列化和空值占位。折叠函数改为 OP/Workflow 共用的 `setDetailSectionCollapsed` / `toggleDetailSection`，每次打开 Workflow 详情重置入参折叠态。
- 用例：`test_tc_x3_execute_workflow` 改为点击 `a.run-name`（运行历史仅名称可点），断言入参 section 默认 `is-collapsed`、箭头为 `▶`、表头不存在、出参 section 可见，点击标题后参数行可见且箭头变为 `▼`。同步修正 `test_tc_x2_execute_op`、`test_tc_x4a2_schedule_wf_job_manual`、`test_tc_x4b2_schedule_wf_job_auto`、`test_tc_x4c2_manual_wf_job`、`test_tc_e3b_workflow_node_timeout` 中陈旧的 `td` 点击，统一改为 `a.run-name`。
- 验证：`pytest tests/ui/test_exec.py::test_tc_x3_execute_workflow -q` 1 passed；`pytest tests/ui/test_exec.py::test_tc_x2_execute_op -q` 4 passed；`pytest tests/ui/test_exec.py::test_tc_x4a2_schedule_wf_job_manual tests/ui/test_exec.py::test_tc_x4c2_manual_wf_job -q` 2 passed；`pytest tests/ui/test_exec.py::test_tc_x4b2_schedule_wf_job_auto -q` 1 passed；`pytest tests/ui/test_history.py -q` 11 passed；`pytest tests/ui/test_errors.py::test_tc_e3b_workflow_node_timeout -q` 1 passed；内联脚本 `node --check` 通过；截图目视确认入参默认折叠、展开后为两列键值表、出参与 OP 样式一致。
- 缺口：未跑完整 `pytest tests/ui -q`（`test_tc_x4b1_schedule_op_job_auto` 需等 cron 到点）；未发布到 `C:\develop\ai-automation`；未执行 `git commit` / `git push`。
