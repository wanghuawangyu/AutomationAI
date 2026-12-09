# 列表排序与 Job 筛选 任务清单

## 1. 任务目标与执行约束

### 1.1 目标

按 `proposal.md` 和 `design.md` 完成：

- 五个列表的后端排序与表头交互。
- 运行历史默认创建时间降序。
- Job 三组筛选及“全部”chip 重置。
- 相关单元测试、接口测试和手工回归。

### 1.2 执行约束

- 全程在本机 Windows 环境执行，不使用云主机。
- 使用现有 Rust + axum + SQLite 结构，不新增数据库字段，不引入前端构建链。
- 页面只改 `resource/ui/`，不改编译产物目录中的副本。
- 单个函数体不超过 120 行。
- 文档与代码使用 UTF-8 无 BOM、LF。
- 不自动执行 `git add` / `commit` / `push`；只有用户明确授权才提交或推送。
- 验证按 L1 静态检查、L2 定向测试、L3 全量回归、L4 手工验收分级执行。

## 2. 里程碑

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 排序基础设施 | 统一排序参数与 SQL 生成 | `ListSort`、`SortDirection`、`parse_sort`、排序辅助函数及单元测试 | `cargo check` 通过；排序解析测试通过 |
| M2 管理列表后端 | Client / OP / Workflow 支持白名单排序 | 三个 API 与 repo 分页排序 | 三个列表升降序、非法参数测试通过 |
| M3 Job 后端 | Job 排序与三组筛选 | `JobFilter` 扩展、`last_run_at`、Job API 排序 | Job 筛选组合、最近运行时间排序测试通过 |
| M4 运行历史后端 | 创建时间默认排序与导出兼容 | Run 分页排序、`idx_runs_created` | 默认排序、四字段排序、导出顺序测试通过 |
| M5 前端通用能力 | 列表排序状态机与表头组件 | `list-page.js` 排序能力、`list-page.css` | 页面可点击表头，三态循环和请求参数正确 |
| M6 页面接入 | 五个列表排序与 Job 筛选 | 五个 HTML 页面改造 | 手工 UI 用例通过，执行历史无变化 |
| M7 回归收口 | 自动化与手工回归 | 测试结果记录、回归结论 | `cargo test` 通过；五个页面及执行历史回归通过 |

## 3. 任务清单

### T01 增加通用排序模型

- 里程碑：M1
- 任务描述：在 repo 查询层增加统一排序模型、参数解析和排序 SQL 生成辅助。
- 涉及文件：
  - `src/repo/query.rs`
  - `src/tests/repo/query.rs`
- 产出物：
  - `SortDirection`：`Asc` / `Desc`，提供 SQL 方向。
  - `ListSort`：保存已校验字段与方向。
  - `parse_sort(q, allowed_fields, default_field)`。
  - `order_by_sql` / `order_by_mapped_sql`：统一处理空值排最后和唯一键兜底。
- 完成判据：
  - 缺省 `sortBy` 返回默认字段降序。
  - `sortOrder` 空串按 `desc`。
  - 非法字段、非法方向返回错误。
  - 空值排序 SQL 包含 `CASE WHEN ... IS NULL`。
  - `cargo check` 通过；`cargo test sort_parser` 通过。
- 依赖：无
- 回退：删除新增模型和测试，不影响现有调用。

### T02 Client / OP / Workflow 后端排序

- 里程碑：M2
- 任务描述：三个管理列表接入排序参数，分页查询按白名单排序。
- 涉及文件：
  - `src/repo/client.rs`
  - `src/repo/op.rs`
  - `src/repo/workflow.rs`
  - `src/api/client.rs`
  - `src/api/op.rs`
  - `src/api/workflow.rs`
  - `src/tests/repo/client.rs`
  - `src/tests/repo/op.rs`
  - `src/tests/repo/workflow.rs`
  - `src/tests/api/client.rs`
  - `src/tests/api/op.rs`
  - `src/tests/api/workflow.rs`
- 产出物：
  - 三个模块各自的 `parse_*_sort` 白名单函数。
  - `list_*_page` 接收 `&ListSort`。
  - API 解析排序，非法参数返回 400 `VALIDATION_ERROR`。
- 完成判据：
  - 三个列表 `createdAt`、`name`、`updatedAt` 升降序正确。
  - 同值按 `client_id` / `op_id` / `workflow_id` 稳定排序。
  - 不传排序参数时保持创建时间降序。
  - 非法 `sortBy` / `sortOrder` 返回 400。
  - `cargo test client_sort`、`cargo test op_sort`、`cargo test workflow_sort` 通过。
- 依赖：T01
- 回退：API 不传排序，repo 恢复固定 `ORDER BY`。

### T03 扩展 JobFilter 与筛选 SQL

- 里程碑：M3
- 任务描述：为 Job 增加触发方式、cron 搜索、是否启动、最近运行结果筛选。
- 涉及文件：
  - `src/repo/job.rs`
  - `src/api/job.rs`
  - `src/tests/repo/job.rs`
  - `src/tests/api/job.rs`
- 产出物：
  - `JobFilter` 新增 `trigger_kind`、`cron_keyword`、`enabled_state`、`last_status`。
  - `from_query` 校验枚举值，非法值返回错误。
  - `sql_filter` 增加对应 WHERE 条件。
  - 保留 `last_failed` 兼容。
- 完成判据：
  - `triggerKind=schedule|manual` 正确。
  - `cronKeyword` 只匹配定时任务 cron 表达式，忽略大小写，去首尾空格。
  - `triggerKind=manual` 与 `cronKeyword` 同时出现返回空结果。
  - `enabledState=yes|no|na` 口径正确，手动任务只落入 `na`。
  - `lastStatus=abnormal` 覆盖 `failed`、`timeout`、`cancelled`、`terminating`。
  - 无 Run 的 Job 不匹配具体状态。
  - 非法枚举返回 400。
  - `cargo test job_filter` 通过。
- 依赖：T01
- 回退：保留旧 `lastFailed` 路径，移除新增筛选参数和 SQL 条件。

### T04 Job 分页排序与最近运行时间

- 里程碑：M3
- 任务描述：Job 分页 CTE 增加 `last_run_at`，支持名称、最近运行时间、最后更新时间排序。
- 涉及文件：
  - `src/repo/job.rs`
  - `src/api/job.rs`
  - `src/tests/repo/job.rs`
  - `src/tests/api/job.rs`
- 产出物：
  - `parse_job_sort`，白名单 `createdAt`、`name`、`lastRunAt`、`updatedAt`。
  - 分页 CTE 中的 `last_run_at` 派生列。
  - 内层和外层一致的排序和唯一键兜底。
- 完成判据：
  - `lastRunAt` 取最新 Run 的 `started_at_ms`。
  - 最新 Run 不存在或未开始时为空，空值排最后。
  - 名称、更新时间、创建时间排序正确。
  - `COUNT(*)` 不计算 `last_run_at`。
  - 分页不重复、不遗漏。
  - `cargo test job_sort` 通过。
- 依赖：T03
- 回退：移除 `last_run_at` 和 Job 排序参数，恢复固定创建时间降序。

### T05 运行历史排序

- 里程碑：M4
- 任务描述：运行历史分页默认改为创建时间降序，支持名称、Target、耗时、创建时间排序。
- 涉及文件：
  - `src/repo/run.rs`
  - `src/api/run.rs`
  - `src/tests/repo/run.rs`
  - `src/tests/api/run.rs`
- 产出物：
  - `parse_run_sort`，白名单 `createdAt`、`name`、`targetName`、`durationMs`。
  - 分页排序函数，默认 `created_at_ms DESC, run_id DESC`。
  - 空值排最后。
- 完成判据：
  - 默认按创建时间降序，不再按开始时间优先。
  - 四个字段升降序正确。
  - `durationMs` 为空排最后。
  - 非法排序返回 400。
  - `cargo test run_sort` 通过。
- 依赖：T01
- 回退：恢复旧 `run_order()` 作为分页排序。

### T06 运行历史索引与导出兼容

- 里程碑：M4
- 任务描述：新增运行历史创建时间索引，保持导出旧排序。
- 涉及文件：
  - `resource/schema.sql`
  - `src/repo/run.rs`
  - `src/tests/repo/run.rs`
- 产出物：
  - `idx_runs_created`。
  - 导出继续使用旧开始时间排序。
- 完成判据：
  - 索引可重复执行，不报错。
  - 运行历史分页默认排序使用创建时间索引。
  - 导出顺序不受页面排序影响。
  - `cargo test run_export` 通过。
- 依赖：T05
- 回退：删除索引；导出逻辑无需回退。

### T07 ListPage 排序状态与表头组件

- 里程碑：M5
- 任务描述：为通用列表状态机增加排序状态、URL 参数、表头 helper 和事件绑定。
- 涉及文件：
  - `resource/ui/list-page.js`
  - `resource/ui/list-page.css`
- 产出物：
  - `state.sortBy`、`state.sortOrder`。
  - `setSort(field)` 三态循环。
  - `snapshot()` 输出排序字段。
  - `buildUrl()` 追加排序参数。
  - `sortHeader(list, field, label, style)`。
  - `bindSort(root, list, beforeSort)`。
  - 可排序表头样式、焦点环、指示器。
- 完成判据：
  - 首次点击降序，第二次升序，第三次恢复默认。
  - 排序变化 `page=1`。
  - 不发送空 `sortBy`。
  - 点击和键盘 Enter / Space 均可触发。
  - 不整页刷新，不重置搜索和筛选。
  - 浏览器刷新后排序清空。
- 依赖：T02、T04、T05
- 回退：移除排序状态和 helper，页面恢复静态表头。

### T08 Client / OP / Workflow 页面接入排序

- 里程碑：M6
- 任务描述：三个管理页面接入可排序表头和事件绑定。
- 涉及文件：
  - `resource/ui/client.html`
  - `resource/ui/op.html`
  - `resource/ui/workflow.html`
- 产出物：
  - 名称、最后更新时间表头可排序。
  - 页面引入 `list-page.css`。
  - 列表容器绑定 `ListPage.bindSort`。
- 完成判据：
  - 三个页面表头排序行为一致。
  - 搜索词、类型 chip、分页、每页数量保留。
  - 表头指示器与请求参数一致。
  - 不可排序表头点击无变化。
- 依赖：T07
- 回退：恢复原表头 HTML，移除 `bindSort` 调用。

### T09 Job 页面三组筛选

- 里程碑：M6
- 任务描述：Job 页面保留“全部 / 需要更新 / 已同步”，移除“最近执行失败”，增加触发方式、是否启动、最近运行结果筛选，并调整“全部”chip。
- 涉及文件：
  - `resource/ui/job.html`
  - `resource/ui/list-page.css`
- 产出物：
  - 保留“全部 / 需要更新 / 已同步”三个同步状态 chip，删除“最近执行失败”chip。
  - 触发方式自定义下拉 + cron 搜索框。
  - 是否启动下拉。
  - 最近运行结果下拉，选项顺序固定。
  - `buildParams` 追加新参数，移除 `lastFailed`。
  - “全部”chip 重置同步状态和三组筛选，保留顶部关键词。
- 完成判据：
  - 页面不再显示“最近执行失败”chip。
  - cron 搜索防抖生效。
  - 选择手动时清空并禁用 cron 搜索框。
  - 外部点击和 Esc 关闭下拉。
  - “异常”选项显示在“成功”和“失败”之间。
  - “全部”chip 重置行为符合用例。
  - 无匹配时显示空列表，控件状态保留。
- 依赖：T03、T07
- 回退：恢复原 Job chip 和 `buildParams`，移除新增控件。

### T10 Job 页面表头排序

- 里程碑：M6
- 任务描述：Job 列表接入名称、最近运行时间、最后更新时间排序。
- 涉及文件：
  - `resource/ui/job.html`
- 产出物：
  - 三个可排序表头。
  - 列表容器绑定排序事件。
- 完成判据：
  - 三个字段三态循环正确。
  - 最近运行时间排序与后端 `lastRunAt` 一致。
  - 排序后同步 chip 和三组筛选保留。
  - 分页回到第 1 页。
- 依赖：T04、T07
- 回退：恢复原表头 HTML 和静态排序。

### T11 运行历史表头与缓存改造

- 里程碑：M6
- 任务描述：运行历史表头接入排序，调整默认文案和结构缓存。
- 涉及文件：
  - `resource/ui/index.html`
- 产出物：
  - “结果 / 耗时”表头。
  - 名称、Target、结果 / 耗时、创建时间可排序。
  - 结构缓存键包含排序状态。
  - 排序前清空结构缓存，排序后整体重绘。
- 完成判据：
  - 默认创建时间降序。
  - 四个字段三态循环正确。
  - 自动刷新保留排序。
  - 排序变化不残留旧顺序。
  - 导出不追加排序参数。
- 依赖：T05、T07
- 回退：恢复“结果”表头和旧结构缓存键。

### T12 补齐自动化测试

- 里程碑：M7
- 任务描述：补齐排序、筛选、错误码和导出兼容的单元与接口测试。
- 涉及文件：
  - `src/tests/repo/query.rs`
  - `src/tests/repo/client.rs`
  - `src/tests/repo/op.rs`
  - `src/tests/repo/workflow.rs`
  - `src/tests/repo/job.rs`
  - `src/tests/repo/run.rs`
  - `src/tests/api/client.rs`
  - `src/tests/api/op.rs`
  - `src/tests/api/workflow.rs`
  - `src/tests/api/job.rs`
  - `src/tests/api/run.rs`
- 产出物：
  - 默认排序、白名单、非法方向、空值排最后、唯一键兜底测试。
  - Job 四组筛选及组合测试。
  - 运行历史默认排序和导出顺序测试。
  - API 400 / 200 分支测试。
- 完成判据：
  - `test-case.md` 中 P0 自动化用例全部覆盖。
  - `cargo test` 全部通过。
  - 测试不依赖真实运行目录或外部网络。
- 依赖：T02、T03、T04、T05、T06
- 回退：按文件删除新增测试，不影响生产代码。

### T13 全量回归与手工验收

- 里程碑：M7
- 任务描述：执行静态检查、全量测试和五个页面的手工验收。
- 涉及文件：无新增代码。
- 产出物：
  - 验证记录：命令、结果、失败项和处理结论。
  - 手工验收结论。
- 完成判据：
  - `cargo check` 通过。
  - `cargo test` 通过。
  - 对 Job 最新 Run 查询和运行历史查询执行 `EXPLAIN QUERY PLAN`，确认命中相关索引或记录未命中原因。
  - 五个列表默认创建时间降序。
  - 每个可排序表头三态循环正确，页码回第 1 页。
  - 排序不整页刷新，搜索和筛选保留。
  - 浏览器刷新后排序清空。
  - Job 三组筛选和“全部”重置通过。
  - 运行历史自动刷新不残留旧顺序。
  - OP / Workflow / Job 执行历史界面无变化。
- 依赖：T08、T09、T10、T11、T12
- 回退：按失败项回退对应任务，不整体回滚已完成模块。

## 4. 依赖关系与关键路径

### 4.1 关键路径

```text
T01 → T02 → T07 → T08
T01 → T03 → T04 → T07 → T10
T01 → T05 → T06 → T11
T02/T03/T04/T05/T06 → T12 → T13
```

### 4.2 可并行关系

在 T01 完成后：

- T02 与 T03 可分别推进，但两者都依赖 T01。
- T05 可与 T02、T03 并行。
- T07 必须等后端排序契约稳定后再改页面。
- T08、T10、T11 在 T07 完成后可按页面分别接入。
- T09 只依赖 T03 和 T07，可与 T10、T11 并行。

### 4.3 外部依赖

- 本机 Rust 工具链和 `cargo` 可用。
- SQLite 测试库可创建。
- 浏览器可访问本地服务，用于 L4 手工验收。
- 不需要新增第三方依赖或前端包管理器。

## 5. 完成判据与验证方式

| 任务 | 验证命令 / 方式 | 通过标准 |
| --- | --- | --- |
| T01 | `cargo check`、`cargo test sort_parser` | 排序解析与 SQL 辅助测试通过 |
| T02 | `cargo test client_sort`、`cargo test op_sort`、`cargo test workflow_sort` | 三个列表排序和 400 分支通过 |
| T03 | `cargo test job_filter` | 四组筛选及组合通过 |
| T04 | `cargo test job_sort` | 最近运行时间与空值排序通过 |
| T05 | `cargo test run_sort` | 默认排序和四字段排序通过 |
| T06 | `cargo test run_export` | 索引可重复创建，导出顺序不变 |
| T07 | 静态检查 + 浏览器手工 | 三态循环、URL 参数、刷新清空通过 |
| T08 | 浏览器手工 | 三个管理页表头排序和筛选保留通过 |
| T09 | 浏览器手工 | 三组筛选、cron 搜索、全部重置通过 |
| T10 | 浏览器手工 | Job 表头排序和筛选保留通过 |
| T11 | 浏览器手工 | 运行历史排序、自动刷新、导出兼容通过 |
| T12 | `cargo test` | 全部测试通过 |
| T13 | `cargo check`、`cargo test`、L4 手工 | 验收标准全部通过 |

## 6. 风险、阻塞与回退

| 风险 / 阻塞 | 影响任务 | 处理 | 回退检查点 |
| --- | --- | --- | --- |
| Job 最新 Run 相关子查询未命中索引 | T04、T13 | 用 `EXPLAIN QUERY PLAN` 检查；必要时评估补充索引，不新增字段 | 保留 T03 的筛选，单独回退 T04 排序 |
| 运行历史结构缓存未正确失效 | T11、T13 | 结构键纳入排序，排序前清空缓存；手工验证自动刷新 | 恢复旧缓存键，先关闭排序接入 |
| 自定义下拉键盘/外部点击异常 | T09、T13 | 事件委托 + Esc/外部点击用例覆盖 | 回退到原生 select + 外部搜索框（需重新确认，不默认采用） |
| 页面脚本改动影响原筛选 | T08、T09、T10、T11 | 只改表头和 `buildParams`，保留原事件处理；逐个页面回归 | 按页面回退 HTML |
| 全量测试出现既有失败 | T12、T13 | 先确认失败是否与本次改动相关；既有失败单独记录，不混入本次结论 | 保留已完成模块，阻断收口 |
| 排序参数与旧调用方不兼容 | T02~T06 | 缺省参数保持默认排序；`lastFailed` 保留 | 移除新增参数解析，恢复固定排序 |

## 7. 范围排除

- 不修改 OP / Workflow / Job 执行历史界面的列、筛选、排序和分页。
- 不新增数据库字段。
- 不实现多列组合排序、拖拽排序、自定义排序规则。
- 不实现拼音排序。
- 不改变运行历史导出排序。
- 不引入 npm、打包器或其他前端构建链。
- 不自动提交或推送代码。

## 8. 追溯关系

| 任务 | 需求来源 | 设计来源 |
| --- | --- | --- |
| T01 | `proposal.md`《排序口径·接口契约》《边界与异常》 | `design.md`《通用排序模型》《接口与数据契约》 |
| T02 | `proposal.md`《排序口径·可排序字段》 | `design.md`《模块划分与职责》《排序 SQL 映射》 |
| T03 | `proposal.md`《Job 筛选》 | `design.md`《Job 新增筛选参数》《Job 筛选控件》 |
| T04 | `proposal.md`《排序口径·可排序字段》 | `design.md`《Job 最新 Run 派生》 |
| T05 | `proposal.md`《运行历史排序》 | `design.md`《接口与数据契约》《前端设计》 |
| T06 | `proposal.md`《运行历史排序》《非目标》 | `design.md`《索引设计》《技术选型与理由》 |
| T07 | `proposal.md`《排序口径·点击与状态规则》 | `design.md`《ListPage 状态》《表头 helper》《样式》 |
| T08 | `proposal.md`《可排序字段》《验收标准》 | `design.md`《页面接入》 |
| T09 | `proposal.md`《Job 筛选·筛选区结构》 | `design.md`《Job 筛选控件》 |
| T10 | `proposal.md`《可排序字段》 | `design.md`《页面接入》 |
| T11 | `proposal.md`《运行历史排序》 | `design.md`《运行历史》《运行历史自动刷新》 |
| T12 | `proposal.md`《验收标准》《边界与异常》 | `test-case.md` 全部用例 |
| T13 | `proposal.md`《验收标准》 | `design.md`《可测性与可观测性》 |

## 9. 里程碑追溯

| 里程碑 | 需求目标 | 设计章节 |
| --- | --- | --- |
| M1 | 排序参数统一、非法参数 400 | `design.md`《接口与数据契约》《通用排序模型》 |
| M2 | Client / OP / Workflow 可排序 | `design.md`《模块划分与职责》《排序 SQL 映射》 |
| M3 | Job 排序与三组筛选 | `design.md`《Job 新增筛选参数》《Job 最新 Run 派生》 |
| M4 | 运行历史默认排序与导出兼容 | `design.md`《索引设计》《技术选型与理由》 |
| M5 | 前端排序状态与表头 | `design.md`《前端设计》 |
| M6 | 五个页面接入与 Job 筛选 | `design.md`《页面接入》《Job 筛选控件》《运行历史》 |
| M7 | 全量验证与回归 | `design.md`《可测性与可观测性》《风险与待确认项》 |
