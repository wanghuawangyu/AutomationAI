# 任务清单：优化界面展示

- 需求目录：`20261205-2257_优化界面展示`
- 依据：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`
- 范围：仅实现顺序与完成判据；需求背景以 `proposal.md` 为准，技术细节以 `design.md` 为准
- 交付方式：只交付代码与测试结果，不构建 release、不部署 7878

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
|---|---|---|---|
| M1 | 数据层与三个历史接口可用 | `job_name` 列与索引、启动迁移回填、引擎写入、Run 返回 `jobName`、三个分页接口 | `cargo test` 通过；三个接口经 curl 验证分页、排序、参数错误、对象不存在、`jobName`/`jobKind` 均符合设计 |
| M2 | 三页“详情 / 执行历史”可用 | `history-tabs.js` 公共组件；Job、Workflow、OP 三页接入 | 三页展开后可切标签、翻页；每次切到执行历史都实时请求；列与分页符合设计 |
| M3 | “查看”/名称超链接与深链可用 | `history-tabs.js` + `index.html` 深链解析与 step 定位 | 三类历史的“查看”和运行历史页名称均为 `<a href>`，都能打开对应详情并定位记录；刷新后仍可复现 |
| M4 | 自动化与回归完成 | Rust 单测、`tests/ui/test_history.py`、全量回归结果 | `cargo test` 全绿；新增 UI 用例全绿；现有 `tests/ui` 全绿 |

## 2. 任务粒度约定

- 单个任务在一轮内可完成，涉及文件控制在一个功能簇内。
- 单个任务可独立验证，验证命令或检查步骤写入完成判据。
- 单个任务可单独回退，回退不依赖后续任务。
- 任务之间只通过已冻结的接口契约、文件或数据库列产生依赖，不共享未提交的中间状态。

## 3. 任务清单

### T1 表结构：`job_name` 列与新索引

- **任务描述**：`job_runs` 增加 `job_name TEXT`；增加 `idx_runs_target(target_kind, target_id, started_at_ms)` 与 `idx_runs_job_started(job_id, started_at_ms)`。
- **涉及模块/文件**：`resource/schema.sql`
- **产出物**：更新后的建表语句与索引定义。
- **对应设计条目**：`design.md` §6.1、§6.2
- **完成判据**：
  1. 用临时 runDir 启动服务：`cargo run -- -c <临时目录> --port <空闲端口>`；
  2. 用 Python 查询 `PRAGMA table_info(job_runs)`，结果包含 `job_name`；
  3. 查询 `sqlite_master`，存在 `idx_runs_target`、`idx_runs_job_started`；
  4. `cargo test` 通过。
- **回退**：删除新增列与索引语句；新库可重建，旧库保留列不影响旧版本。

### T2 启动迁移：补列与回填

- **任务描述**：启动时对 `job_runs` 执行 `ensure_column(job_name)`；回填持久运行名称，优先取当前 `jobs.name`，取不到取 `job_runs.name`；回填条件为 `NULL` 或空字符串；单次 OP/Workflow 的虚拟运行回填对象名称，Job 删除后的重跑/重试保持 `NULL`；失败仅记录告警，不阻塞启动。
- **涉及模块/文件**：`src/main.rs`
- **产出物**：迁移与回填代码。
- **对应设计条目**：`design.md` §6.3、§11
- **完成判据**：
  1. 构造无 `job_name` 列的旧库副本，内含 1 条 Job 仍存在的持久运行、1 条 Job 已删除的持久运行、1 条 Job 已删除且 `job_name` 为空字符串的持久运行、1 条虚拟运行；
  2. 用该库启动服务，查询四条记录的 `job_name`：分别为当前 Job 名、原 `job_runs.name`、原 `job_runs.name`、`NULL`；
  3. 再次启动同一库，四条记录值不变；
  4. `cargo test` 通过，启动日志无未处理错误。
- **回退**：移除迁移代码；已补列保留，旧逻辑不读取该列。

### T3 引擎写入快照与 Run 返回 `jobName`

- **任务描述**：`engine::create_run_for_job` 写入 `job_name = job.name`；`engine::create_virtual_run` 对单次 OP/Workflow 写入对象名称，对 Job 删除后的重跑/重试写入 `NULL`；`run_rerun` / `run_retry` 复用这两个创建函数，不另写写入逻辑；`repo::run_json` 增加 `jobName` 字段，旧字段保持不变。
- **涉及模块/文件**：`src/engine.rs`、`src/repo/run.rs`
- **产出物**：写入逻辑与 API 字段映射。
- **对应设计条目**：`design.md` §6.4、§5.2
- **完成判据**：
  1. `cargo test engine` 通过；
  2. 创建持久 Job 运行后，`GET /api/runs/:id` 返回的 `jobName` 等于 Job 名；
  3. 单次 OP、单次 Workflow 运行的 `jobName` 为对象名称；
  4. `GET /api/runs` 与 `GET /api/runs/:id` 的旧字段名与值不变；
  5. 重跑/重试路径：目标 Job 存在时写当前 Job 名，Job 已删除时创建虚拟运行且 `jobName=null`；直接运行 OP/Workflow 时写对象名称。
- **回退**：还原 `src/engine.rs`、`src/repo/run.rs`；`job_name` 可空，不影响旧逻辑。

### T4 Repo：三个历史分页查询

- **任务描述**：新增历史查询模块，实现 Job、Workflow、OP 三组 `count + page` 查询；返回项包含 `jobKind`、`jobName`；OP 使用 `step_records JOIN job_runs`，返回设计约定的扁平字段；排序与空值回退按设计执行。
- **涉及模块/文件**：`src/repo/history.rs`（新增）、`src/repo/mod.rs`、`src/tests/repo/history.rs`（新增）、`src/tests/repo/mod.rs`
- **产出物**：三个查询函数、count 函数及对应单元测试。
- **对应设计条目**：`design.md` §5.2～§5.4、§9.2
- **完成判据**：
  1. `cargo test repo::history` 通过；
  2. 测试覆盖：过滤条件正确、`COALESCE` 排序、limit/offset、count 与 items 一致；
  3. OP 测试覆盖同一 Run 多 `activation_seq`、多 `retry_seq` 的排序；
  4. 持久运行与虚拟运行的 `jobKind`、`job_name` 映射正确（含 `NULL`）。
- **回退**：删除新模块与 `mod` 声明；不影响现有接口。

### T5 API：三个历史接口与路由

- **任务描述**：新增三个 handler，解析 `page`、`pageSize`，校验对象存在，调用 repo，按统一结构返回；注册三条路由。
- **涉及模块/文件**：`src/api/history.rs`（新增）、`src/api/mod.rs`
- **产出物**：`GET /api/jobs/:id/runs`、`GET /api/workflows/:id/runs`、`GET /api/ops/:id/runs`。
- **对应设计条目**：`design.md` §5.1～§5.5、§8
- **完成判据**：
  1. `cargo test` 通过；
  2. curl 验证正常分页：返回 `{items,total,page,pageSize}`，字段名与设计一致；
  3. `page=0`、`pageSize=101` 返回 400 `VALIDATION_ERROR`；
  4. 不存在的 Job/Workflow/OP 分别返回 404 `JOB_NOT_FOUND`、`WORKFLOW_NOT_FOUND`、`OP_NOT_FOUND`；
  5. 超过末页返回 200 与空 `items`。
- **回退**：移除新增路由与 handler；前端未接入前无外部影响。

### T6 后端单测：迁移、引擎与 `jobName`

- **任务描述**：补齐迁移回填、幂等、虚拟运行 `NULL`、引擎写入快照、`run_json` 字段映射的单元测试。
- **涉及模块/文件**：`src/tests/repo/migrate.rs`、`src/tests/engine.rs`、`src/tests/repo/run.rs`、`src/tests/repo/mod.rs`（不存在则新增并注册）
- **产出物**：迁移与快照相关测试。
- **对应设计条目**：`design.md` §6.3、§6.4、§12.1
- **完成判据**：
  1. `cargo test` 全绿；
  2. 新增测试使用临时库，可重复执行，不依赖真实运行目录；
  3. 覆盖 Job 存在、Job 已删除、空字符串、虚拟运行四种回填结果及重复启动幂等。
- **回退**：仅测试文件，回退不影响功能。

### T7 前端公共组件 `history-tabs.js`

- **任务描述**：实现标签栏、详情节点挂载、历史表格、分页、空态与错误态、请求竞态保护；历史标签每次激活重置 `page=1` 并实时请求，不使用缓存；操作列支持输出 `<a href>` 查看链接。
- **涉及模块/文件**：`resource/ui/history-tabs.js`（新增）
- **产出物**：供三页调用的 `mountHistoryTabs(options)` 及内部格式化函数。
- **对应设计条目**：`design.md` §3、§4.1、§4.2、§8
- **完成判据**：
  1. 页面加载该脚本无 JS 报错；
  2. 用 mock endpoint 验证：首次激活发请求、切走再切回重新发请求、翻页发请求、失败显示重试入口；
  3. 快速连续切换时，只渲染最后一次请求结果；
  4. 空数据与接口错误分别显示空态、错误态；
  5. 分页按钮按 `total` 禁用边界；异常空页显示空态并保留 `total`，不自动回退；
  6. 操作列“查看”为 `<a href>`，不得只绑定 JS 点击。
- **回退**：删除该文件；三页尚未接入，无影响。

### T8 Job 页接入

- **任务描述**：删除列表 Target 列及对应单元格；仅移除展示列，保留 `target_name` 搜索条件；在最近运行结果之后增加“最近运行时间”，取 `lastRun.startedAtMs`，与最近运行结果同源；展开区改为“详情 / 执行历史”双标签，历史接入 `/api/jobs/:id/runs`；“查看”输出 `index.html?runId=<runId>` 的 `<a href>` 超链接。
- **涉及模块/文件**：`resource/ui/job.html`
- **产出物**：Job 列表与展开区改造。
- **对应设计条目**：`design.md` §4.1、§5.2
- **完成判据**：
  1. 表头无 Target，存在“最近运行时间”，列顺序符合设计；
  2. 展开默认停在“详情”，切到“执行历史”触发新接口请求；
  3. 历史列为 Job 运行粒度，分页默认 5 条；
  4. `pytest tests/ui/test_job.py -q` 通过；
  5. `pytest tests/ui/test_workspace.py -q` 通过，依赖 `.detail-panel` 的用例不受影响；
  6. 搜索框输入 Target 名称仍能匹配该 Job。
- **回退**：还原 `resource/ui/job.html`；后端接口保留。

### T9 Workflow 页接入

- **任务描述**：展开区改为“详情 / 执行历史”双标签；历史接入 `/api/workflows/:id/runs`；“查看”输出 `index.html?runId=<runId>` 的 `<a href>` 超链接；Job 名称取 `jobName`；单次 OP/Workflow 显示对象名称；为空且 `jobKind=virtual` 显示“单次执行”，`jobKind=persistent` 的异常空快照显示 `-`。
- **涉及模块/文件**：`resource/ui/workflow.html`
- **产出物**：Workflow 展开区改造。
- **对应设计条目**：`design.md` §4.1、§5.3
- **完成判据**：
  1. 展开默认“详情”，切历史触发请求；
  2. 历史列、排序、分页符合设计；
  3. 单次运行显示对象名称；无名称虚拟运行显示“单次执行”；持久运行空快照显示 `-`；
  4. `pytest tests/ui/test_workflow.py -q` 通过。
- **回退**：还原 `resource/ui/workflow.html`。

### T10 OP 页接入

- **任务描述**：展开区改为“详情 / 执行历史”双标签；历史接入 `/api/ops/:id/runs`；“查看”输出带 `runId/stepId/activationSeq/retrySeq` 的 `<a href>` 超链接；按 step 粒度展示，结果、开始时间、耗时取 `step*` 字段；Job 名称取 `jobName`；单次 OP/Workflow 显示对象名称；为空且 `jobKind=virtual` 显示“单次执行”，`jobKind=persistent` 的异常空快照显示 `-`。
- **涉及模块/文件**：`resource/ui/op.html`
- **产出物**：OP 展开区改造。
- **对应设计条目**：`design.md` §4.1、§5.4
- **完成判据**：
  1. 同一 Run 的多次 activation/retry 在历史中显示为多行；
  2. 切到历史标签时按 `page=1` 发起请求；
  3. 列、排序、分页符合设计；
  4. 单次运行显示对象名称；无名称虚拟运行显示“单次执行”；持久运行空快照显示 `-`；
  5. `pytest tests/ui/test_op.py -q` 通过。
- **回退**：还原 `resource/ui/op.html`。

### T11 `index.html` 深链承接

- **任务描述**：解析 `runId`、`stepId`、`activationSeq`、`retrySeq`；请求 Run 详情；按 `target.kind` 打开 OP 或 Workflow 详情；按三元组定位 step 记录；`stepId` 存在但记录不匹配时回退该 step 最新记录，`stepId` 不存在时回退该 Run 默认最新记录；运行历史页名称列改为 `index.html?runId=<runId>` 的 `<a href>` 超链接；Workflow 节点点击与执行记录切换时用 `history.replaceState` 同步 URL。
- **涉及模块/文件**：`resource/ui/index.html`
- **产出物**：深链入口、详情切换与 step 定位逻辑。
- **对应设计条目**：`design.md` §4.3、§8
- **完成判据**：
  1. 手工访问三类 URL：Job 运行、Workflow 运行、OP step（含 retry 区分），均定位正确；
  2. `runId` 不存在时回到列表并给出提示；
  3. `stepId` 存在但 `activationSeq/retrySeq` 不匹配时，选中该 step 最新记录；
  4. `stepId` 不存在时，选中该 Run 默认最新记录；
  5. 刷新页面后定位结果一致；
  6. 运行历史页名称列为 `<a href>`，左键当前窗口打开，右键可新窗口打开；
  7. 点击 Workflow 节点、切换执行记录后 URL 参数同步更新，刷新可复现；
  8. `pytest tests/ui/test_exec.py -q` 通过。
- **回退**：移除查询参数解析；原有进入方式不受影响。

### T12 新增 `tests/ui/test_history.py`

- **任务描述**：新增自动化用例，覆盖三个接口的分页与错误、三页历史与实时刷新、列严格性、触发方式映射、waiting/running/terminating 状态、空态、详情不变、Job 搜索 Target、空快照降级、深链两级回退、Job 删除后名称展示、执行历史“查看”与运行历史名称的 `<a href>` 形态。
- **涉及模块/文件**：`tests/ui/test_history.py`（新增）
- **产出物**：可重复执行的 API 与 Playwright 用例。
- **对应设计条目**：`design.md` §12.1；`test-case.md` 第 2、4、5 节（第 3 节迁移/引擎用例由 T6 覆盖）
- **完成判据**：
  1. `pytest tests/ui/test_history.py -q` 全绿；
  2. 用例使用 `conftest` 的临时实例，不依赖 7878；
  3. 用请求计数或响应差异断言“每次切到执行历史都重新请求”；
  4. 覆盖 Job 删除后 Workflow/OP 历史仍显示快照名称；
  5. 覆盖 Job 历史 `manual/schedule/retry` 映射、三页严格列、`waiting` 状态、空态文案、持久运行空快照显示 `-`、Job 搜索 Target、深链两级回退，以及“查看”/名称链接的 `href`。
- **回退**：删除测试文件；不影响功能。

### T13 OP 执行详情布局优化

- **任务描述**：OP 详情标题补 `run.name`（缺失显示 `-`）；执行历史下拉框并入标题行；入参与正文独立折叠且默认折叠，进入详情和切换执行记录时重置；输出区最大高度改为 420，正文保持 280；Workflow 无 StepRecord 的 OP 节点置灰并禁止点击。
- **涉及模块/文件**：`resource/ui/index.html`、`resource/ui/workflow-canvas.js`、`resource/ui/workflow-canvas.css`、`tests/ui/test_history.py`
- **产出物**：OP 执行详情布局与无记录节点交互。
- **对应设计条目**：`design.md` §4.3、§4.4；`test-case.md` 第 6 节
- **完成判据**：
  1. 标题为 `执行详情: <targetname>(<run_name>)`，无 Run 时括号内为 `-`；
  2. 执行历史下拉框紧跟标题，原独立区块删除；
  3. 入参、正文默认折叠，独立切换；进入详情及切换记录后均折叠；
  4. 输出 `max-height=420`、正文 `max-height=280`，长内容内部滚动；
  5. 无记录节点置灰、不可点击且不进入 OP 详情；
  6. `pytest tests/ui/test_history.py tests/ui/test_exec.py -q` 通过。
- **回退**：还原 `index.html`、`workflow-canvas.*` 与对应测试；不影响 API 与数据。

### T14 执行详情开始与结束时间

- **任务描述**：在 OP 与 Workflow 执行详情的 `info-grid` 中，于“耗时”后增加“开始时间”“结束时间”。OP 取当前选中 StepRecord 的 `startedAtMs` / `finishedAtMs`，切换“第 N 次执行”时同步；Workflow 取当前 Run 的 `startedAtMs` / `finishedAtMs`。统一格式 `YYYY-MM-DD HH:mm:ss`，空值显示 `-`。
- **涉及模块/文件**：`resource/ui/index.html`、`tests/ui/test_history.py`
- **产出物**：执行详情起止时间展示与切换联动。
- **对应设计条目**：`design.md` §4.4；`test-case.md` 第 6 节
- **完成判据**：
  1. OP 详情时间随选中的“第 N 次执行”变化；
  2. Workflow 详情时间取当前 Run；
  3. 缺失或非法时间显示 `-`；
  4. 字段顺序为状态、耗时、开始时间、结束时间、工作区；
  5. `pytest tests/ui/test_history.py -q` 通过。
- **回退**：还原 `index.html` 与测试；不涉及 API、数据库和引擎。

### T15 Workflow 画布尺寸与滚动条

- **任务描述**：Workflow 编辑界面容器保持 600px，画布宽度预设为 `.dag-scroll` 可用宽度的 1.5 倍、高度保持 832px；节点内容超出预设时按实际边界继续扩展；编辑页始终显示水平/垂直滚动条，节点可拖到原容器边界之外；编辑页扣除 320px 节点详情面板，行内详情扣除 260px 节点配置面板；窗口 resize、编辑面板拖拽调宽后重算。
- **涉及模块/文件**：`resource/ui/workflow.html`、`resource/ui/index.html`、`tests/ui/test_workflow.py`
- **产出物**：编辑画布 1.5 倍宽 / 固定 832px 高预设、容器固定高度、自定义水平/垂直滚动条、右侧面板预留与尺寸重算逻辑。
- **对应设计条目**：`design.md` §4.6；`proposal.md` §4.7、§7.8
- **完成判据**：
  1. 编辑页 `.dag-card` 高度保持 600px，画布宽度不小于 `.dag-scroll` 可用宽度的 1.5 倍、高度保持 832px；水平/垂直滚动条始终可见；
  2. 节点可拖到原容器边界之外（例如 x > 原容器宽度），不被旧边界截停；画布预设边界仍限制拖动最大值；
  3. 行内查看详情容器高度为 400px，画布高度不小于 400px；高节点场景画布增高、容器不变，垂直滚动条可拖动；
  4. 行内详情右侧 260px 节点配置面板不被画布覆盖；窗口 resize 或编辑面板调宽后尺寸同步更新；
  5. `pytest tests/ui/test_workflow.py -q` 通过。

### T16 全量回归与手工冒烟

- **任务描述**：执行 Rust 全量测试、现有 UI 用例全量、手工冒烟清单，记录结果；不构建 release、不部署 7878。
- **涉及模块/文件**：无（仅验证）
- **产出物**：回归结果摘要。
- **对应设计条目**：`design.md` §12；`test-case.md` 第 7 节
- **完成判据**：
  1. `cargo test` 全绿；
  2. `tests/ui` 各文件全量通过；
  3. 手工清单通过：Job 列调整、Job 搜索 Target、三页切标签与翻页、查看/名称超链接跳转、右键新窗口、删除 Job 后 Workflow/OP 名称、旧库启动迁移（含空字符串）。
  4. 回归记录列出执行命令、通过数量、失败项（如有）。
- **回退**：不涉及代码。

## 4. 实现顺序与关键路径

```text
T1 → T2 → T4 → T5 → T7 → T8 ┐
              T3 ┘          ├→ T11 → T12 → T13 → T14 → T15 → T16
              T6             T9 ┤
                             T10┘
```

- **关键路径**：T1 → T2 → T4 → T5 → T7 → T8 → T11 → T12 → T13 → T14 → T15 → T16。
- **可并行**：
  - T3 与 T4 在 T2 完成后并行；
  - T6 在 T3、T4 完成后即可执行；
  - T8、T9、T10 在 T7 契约冻结后并行。
- **串行约束**：
  - T2 必须在 T1 后；
  - T7 必须在 T5 后；
  - T11 必须在 T8、T9、T10 后；
  - T13 在 T12 后，T14 在 T13 后，T15 在 T14 后，T16 最后。

## 5. 依赖关系

### 5.1 任务间依赖

| 任务 | 前置任务 |
|---|---|
| T2 | T1 |
| T3 | T1 |
| T4 | T2 |
| T5 | T4 |
| T6 | T3、T4 |
| T7 | T5 |
| T8 | T7 |
| T9 | T7 |
| T10 | T7 |
| T11 | T8、T9、T10 |
| T12 | T11 |
| T13 | T12 |
| T14 | T13 |
| T15 | T14 |
| T16 | T15 |

### 5.2 外部依赖

| 依赖 | 用途 | 状态 |
|---|---|---|
| Rust 工具链与 `CARGO_TARGET_DIR` | 编译、单测 | 已有 |
| Python 3.12、pytest、Playwright | `tests/ui` | 已有 |
| 临时 runDir 与空闲端口 | 集成测试、旧库迁移验证 | 测试内创建 |
| 无网络、无额外权限要求 | - | - |

## 6. 完成判据与验证命令

| 任务 | 验证命令或检查 |
|---|---|
| T1 | 临时实例启动 + Python 查 `PRAGMA table_info` 与 `sqlite_master`；`cargo test` |
| T2 | 旧库副本启动两次 + 查询四条记录 `job_name`；`cargo test` |
| T3 | `cargo test engine`；curl `GET /api/runs/:id` 断言 `jobName` |
| T4 | `cargo test repo::history` |
| T5 | curl 正常分页、400、404、超末页；`cargo test` |
| T6 | `cargo test` |
| T7 | 浏览器加载无报错；mock 请求行为检查 |
| T8 | `pytest tests/ui/test_job.py -q`；`pytest tests/ui/test_workspace.py -q` |
| T9 | `pytest tests/ui/test_workflow.py -q` |
| T10 | `pytest tests/ui/test_op.py -q` |
| T11 | 手工 URL 用例；`pytest tests/ui/test_exec.py -q` |
| T12 | `pytest tests/ui/test_history.py -q` |
| T13 | `pytest tests/ui/test_history.py tests/ui/test_exec.py -q` |
| T14 | `pytest tests/ui/test_history.py -q` |
| T15 | `pytest tests/ui/test_workflow.py -q`；手工检查 1680 / 1000 视口及高节点场景 |
| T16 | `cargo test`；`tests/ui` 全量；手工清单 |

## 7. 回退与风险

| 风险或阻塞 | 影响 | 降级与回退 | 检查点 |
|---|---|---|---|
| T2 回填在较大表上持锁 | 启动变慢 | 改为按 rowid 分批 UPDATE；仍失败则跳过回填并告警 | T2 完成后提交，可单独回退 |
| T5 接口契约与前端预期不一致 | T7 返工 | T5 完成后先用 curl 固化响应样例，再开始 T7 | T5 提交为契约冻结点 |
| T7 组件行为不稳定 | 三页同时受影响 | 先接入 Job 页验证，再并行 T9、T10 | T8 通过为组件验收点 |
| T11 找不到 Run 或 step | 查看跳转失败 | Run 不存在回列表；step 记录不匹配选该 step 最新；step 不存在选 Run 默认最新 | T11 单独提交，可回退为仅跳 Run 不定位 step |
| 现有 UI 用例依赖旧 DOM | 回归失败 | 在 T8～T10 内同步修正选择器或列断言，不改业务断言 | 每页任务独立提交 |
| 迁移测试污染真实库 | 数据风险 | 迁移验证只使用临时 runDir 或旧库副本 | T2 开始前准备副本 |

## 8. 范围排除

1. 不构建 release、不部署 7878。
2. 不改 `GET /api/runs` 的查询与分页行为，仅新增 `jobName` 字段。
3. 不做自动轮询、状态筛选、关键字搜索、游标分页。
4. 不改运行引擎执行语义、重试与重跑规则。
5. 不改三个页面详情字段与顺序。
6. 不更新 `docs/202610/...` 旧设计文档。

## 9. 追溯关系

| 里程碑 | `proposal.md` 目标 | `design.md` 章节 |
|---|---|---|
| M1 | 目标 4：`job_name` 快照；为目标 2、3 提供数据与接口基础 | §2、§3、§5、§6、§8、§9、§11 |
| M2 | 目标 1：Job 列表字段调整；目标 2：三页双标签与执行历史 | §3、§4.1、§4.2、§5.1～§5.4、§7、§8 |
| M3 | 目标 3：查看跳转 | §4.3、§8 |
| M4 | 全部目标的质量保障 | §12、§13 |

## 补充（2026-12-11）

### T17 OP 编辑区正文固定高度

- [新增] **任务描述**：OP 编辑界面的正文控件 `textarea#contentArea` 固定为 `540px` 高；内容不足时保持 `540px`，内容超出时控件内部纵向滚动；禁用纵向手动拖拽。
- [新增] **涉及模块/文件**：`resource/ui/op.html`、`tests/ui/test_op_content_increment.py`
- [新增] **产出物**：OP 编辑区固定高度与内部滚动。
- [新增] **对应设计条目**：`design.md` 补充 1；`proposal.md` 补充 1
- [新增] **完成判据**：
  1. 打开新建或编辑 OP，`#contentArea` 计算高度为 `540px`；
  2. 内容不足 `540px` 时不收缩，内容超过 `540px` 时 `scrollHeight > clientHeight` 且出现纵向滚动；
  3. `#contentArea` 的 `resize` 为 `none`，不能通过拖拽改变高度；
  4. `pytest tests/ui/test_op_content_increment.py -q` 通过。
- [新增] **回退**：删除 `#contentArea` 固定高度样式；恢复 `.field textarea` 原有 `resize:vertical;min-height:70px` 行为。
- [新增] **状态**：已完成（2026-12-11）

### T18 脚本换行兼容 CRLF 与 LF

- [新增] **任务描述**：新增前端换行归一化函数；OP 管理页展开详情正文与 OP 执行详情正文统一按 `pre-wrap` 展示；切换执行历史时同步刷新正文快照；“查看 vX 定义”弹窗同样归一化。
- [新增] **涉及模块/文件**：`resource/ui/api.js`、`resource/ui/op.html`、`resource/ui/index.html`、`tests/ui/test_op_content_increment.py`
- [新增] **产出物**：两处脚本正文对 CRLF/LF 的换行兼容，以及执行历史正文同步。
- [新增] **对应设计条目**：`design.md` 补充 2；`proposal.md` 补充 2
- [新增] **完成判据**：
  1. OP 管理页展开详情正文对 CRLF、LF 脚本均按实际行显示，不折叠为一行；
  2. OP 执行详情正文对 CRLF、LF `bodySnapshot` 均按实际行显示；
  3. 切换“第 N 次执行”后正文与所选记录一致；
  4. `pytest tests/ui/test_op_content_increment.py -q` 通过。
- [新增] **回退**：还原 `api.js`、`op.html`、`index.html` 的换行归一化与样式；不涉及后端、接口和数据库。
- [新增] **状态**：已完成（2026-12-11）

### T19 Workflow 行内查看画布固定 480px 与外层动态高度

- [新增] **任务描述**：把 `workflow.html` 行内查看详情的画布可视区固定为 `480px`；入参/出参表格自然撑高；`.detail-canvas` 改为自适应高度，避免参数多时画布被压缩。T15 第 3 条的 400px 口径为历史记录，本次以 480px 为准。
- [新增] **涉及模块/文件**：`resource/ui/workflow.html`、`tests/ui/test_workflow.py`
- [新增] **产出物**：列表行内查看的 480px 画布、动态卡片高度和内部纵向滚动。
- [新增] **对应设计条目**：`design.md` 补充 4；`proposal.md` 补充 4
- [新增] **完成判据**：
  1. 2 组入参/出参时，`.dc-body` 高度为 `480px`，`.detail-canvas` 高度大于 `480px`；
  2. 15 组入参/出参时，`.dc-body` 仍为 `480px`，`.detail-canvas` 随参数区增高，画布不被压缩；
  3. End 节点 `y=700` 时，`.dc-scroll` 可纵向滚动到最下节点，右侧面板仍为 `260px`；
  4. 编辑界面 `.dag-card` 600px、画布 832px、双滚动条行为不变；
  5. `pytest tests/ui/test_workflow.py -q` 通过。
- [新增] **回退**：恢复 `.detail-canvas{height:400px}`、`.dc-body{flex:1}` 和 `dcCanvasSize()` 的 400 下限；还原 `test_workflow.py` 中 480px 断言。
- [新增] **状态**：已完成（2026-12-11）
- [新增] **完成说明**：2/5/15 组参数实测 `.dc-body` 均为 `480px`，卡片高度分别为 `618/693/943px`；`test_workflow.py` 全量通过。

### T20 Workflow 执行详情画布随节点高度增长

- [新增] **任务描述**：`index.html` 执行详情按节点最大 `y` 计算画布高度，修复高节点被固定 400px 画布和 `overflow-y:hidden` 裁切的问题。
- [新增] **涉及模块/文件**：`resource/ui/index.html`、`tests/ui/test_exec.py`
- [新增] **产出物**：执行详情画布高度计算、容器自然撑高和高节点可见性。
- [新增] **对应设计条目**：`design.md` 补充 5；`proposal.md` 补充 5
- [新增] **完成判据**：
  1. `layoutExecNodes()` 返回 `height = max(400, maxY + NODE_H + 24)`；
  2. `renderExecCanvas()` 把该高度传给 `WFCanvas.render()`；
  3. End 节点 `y=700` 时，`#execCanvas` 高度不小于 `746`，`.exec-dag-scroll` 高度同步，End 节点完整可见；
  4. 15 行入参 + 15 行出参时，`.exec-dag` 高度不因参数区变化而缩小；
  5. 横向滚动、节点点击进入 OP 执行详情不变；
  6. `pytest tests/ui/test_exec.py -q` 通过。
- [新增] **回退**：移除 `layoutExecNodes()` 的高度返回值，`renderExecCanvas()` 不再传 `height`，恢复画布默认 400px。
- [新增] **状态**：已完成（2026-12-11）
- [新增] **完成说明**：End 节点 `y=700` 时画布高度 `770px`，`.exec-dag-scroll` 可视高度 `770px`、`scrollHeight` 同为 `770px`，End 节点完整可见；`test_exec.py` 全量通过。

### T21 增量回归与手工冒烟

- [新增] **任务描述**：完成 T19、T20 后执行 Workflow 查看、执行详情及相关历史页面回归，记录 2/5/15 组参数和高节点场景结果。
- [新增] **涉及模块/文件**：无（仅验证）
- [新增] **产出物**：增量回归结果摘要。
- [新增] **对应设计条目**：`design.md` 补充 6；`test-case.md` 第 10 节
- [新增] **完成判据**：
  1. `pytest tests/ui/test_workflow.py tests/ui/test_exec.py tests/ui/test_history.py -q` 通过；
  2. 手工检查列表行内查看 2/5/15 组参数，画布均不低于 480px；
  3. 手工检查执行详情 End 节点 `y=700`，节点可完整显示；
  4. 手工检查编辑界面 600/832、横向滚动、右侧面板无回归；
  5. 记录执行命令、通过数量和失败项（如有）。
- [新增] **回退**：不涉及代码。
- [新增] **状态**：已完成（2026-12-11）
- [新增] **完成说明**：`test_workflow.py + test_exec.py` 21 passed，`test_history.py` 11 passed；手工复测 2/5/15 组参数及高节点场景通过。`test_history.py` 结束时出现一次测试进程 `Popen.__del__` 的 `WinError 6` 清理告警，不影响用例结果。

### T22 编辑器入参绑定动态同步（增量 3）

- [新增] **任务描述**：「Workflow 入参」绑定下拉改读入参表实时草稿；入参增/删/改名联动节点面板；保存前清洗悬空 `workflow_input` 绑定。
- [新增] **涉及模块/文件**：`resource/ui/workflow.html`
- [新增] **对应设计条目**：`design.md` 补充 7.1 / 7.2
- [新增] **完成判据**：新建工作流添加入参后下拉实时可选；删除后下拉实时消失；`test_tc_w5_workflow_input_dynamic_binding` 通过。
- [新增] **回退**：还原 `buildWorkflowInputOptions` 读 `WORKFLOW_BY_NAME`、移除 `syncOnWfInputChange`/`onWfInputRowInput` 与清洗块。
- [新增] **状态**：已完成（2026-12-14）
- [新增] **完成说明**：根因是下拉读已保存数据而草稿仅存 DOM；修复后 TC-W5 红→绿（新建/编辑/删除/清洗/再绑定全链路）。

### T23 绑定切换持久化（增量 3）

- [新增] **任务描述**：字面量切「Workflow 入参」时同步带入下拉视觉选中的第一个入参，避免空 `inputName` 被清洗回落字面量。
- [新增] **涉及模块/文件**：`resource/ui/workflow.html`（`setBindingKind`）
- [新增] **对应设计条目**：`design.md` 补充 7.3
- [新增] **完成判据**：`test_tc_w6_literal_to_wf_input_persist` 断言保存后 API 为 `workflow_input/p1` 且重开面板 radio 选中。
- [新增] **回退**：还原 `setBindingKind` 的 `inputName: b.inputName || ''`。
- [新增] **状态**：已完成（2026-12-14）
- [新增] **完成说明**：TC-W6 红（复现落库 `{'kind':'literal','value':''}`）→ 修后绿；顺带修复 TC-W5 第二次保存后断言竞态（保存成功以版本弹窗关闭为准）。

### T24 OP 行内正文限高（增量 3）

- [新增] **任务描述**：查看详情正文限高 480px 容器内滚动，超长脚本不撑开详情（初版 560px，2026-12-14 用户确认调 480）。
- [新增] **涉及模块/文件**：`resource/ui/op.html`
- [新增] **对应设计条目**：`design.md` 补充 7.4
- [新增] **完成判据**：`test_tc_o3_op_detail_content_scroll` 断言 `max=480`、`scrollHeight>clientHeight`、末行完整渲染。
- [新增] **回退**：移除 `.detail-content-scroll` 容器与样式。
- [新增] **状态**：已完成（2026-12-14）

### T25 正文/输出复制按钮（增量 3）

- [新增] **任务描述**：OP 行内查看正文、OP 编辑器正文、OP 执行详情正文与输出四处右上角浮动复制按钮；`api.js` 共享复制函数并统一换行符（`\r\n→\n`）。
- [新增] **涉及模块/文件**：`resource/ui/api.js`、`resource/ui/op.html`、`resource/ui/index.html`
- [新增] **对应设计条目**：`design.md` 补充 7.4 / 7.5
- [新增] **完成判据**：`test_clipboard.py` 三用例通过（剪贴板 CRLF 归一后与源一致、行数一致、输出无 `\r` 残留差异）。
- [新增] **回退**：移除 `copyTextToClipboard`/`copyFromWrap` 与四处 `.copy-wrap` 结构。
- [新增] **状态**：已完成（2026-12-14）

### T26 增量 3 回归

- [新增] **任务描述**：编辑器与运行历史相关页面回归。
- [新增] **对应设计条目**：`design.md` 补充 7.6
- [新增] **完成判据**：`test_workflow.py + test_exec.py + test_runs.py` 30/30；`test_op.py + test_op_content_increment.py` 9/9；`test_history.py + test_exec.py` 24/24；`test_exec.py + test_runs.py + test_history.py + test_force_terminate.py` 45/45。
- [新增] **状态**：已完成（2026-12-14）
- [新增] **完成说明**：各组合全部通过；`test_clipboard.py` 3/3。
