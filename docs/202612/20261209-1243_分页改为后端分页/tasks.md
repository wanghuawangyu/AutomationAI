# 分页改为后端分页 - 任务清单

## 1. 里程碑划分

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 后端分页契约 | 五个管理列表与四个 options 接口真正后端分页 | `paging.rs`、`query.rs`、五个 repo 分页函数、五个 handler、options 路由、索引 | 接口测试通过；`total` 与 `items` 同事务；`EXPLAIN` 命中索引 |
| M2 前端五列表 | 五个页面只渲染当前页，保持 `pageSize` 与筛选 | `list-page.js`、`api.js` 缓存改造、五个页面改造 | Playwright 断言请求参数与 DOM 行数；刷新恢复初始 |
| M3 Workflow 编辑器 | OP 库 1000/页、服务端搜索、拖拽拉详情 | `workflow.html` 的 OP 库与节点创建改造、详情预取 | 不依赖全量 OP；节点绑定正确；详情缺失不阻断画布 |
| M4 CLI | 服务端分页、快照循环、options 名称解析 | `get_query`、分页列表、快照循环、`resolve_entity` | CLI 集成测试通过；快照序号稳定 |
| M5 测试与文档 | 全量回归、文档同步、审核收敛 | 后端/UI/CLI 测试更新、接口文档、`validation.md` 闭环 | `cargo test`、UI 分组、CLI 集成、`EXPLAIN` 全通过；连续 3 次审核无问题 |

## 2. 任务清单

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 前置 | 完成判据 | 设计追溯 |
| --- | --- | --- | --- | --- | --- | --- |
| T01 | 新建统一分页模块，删除 `list_json` 伪分页 | `src/api/paging.rs`、`src/util.rs`、`src/tests/util.rs` | `PageQuery`、`parse_page_query`、`parse_options_query`、`page_json` | 无 | `cargo test` 中分页默认值/边界/非法值用例通过；全仓库无 `list_json(` 调用 | 设计 4.1、5.7 |
| T02 | 新建 SQL 过滤构造器与 Client 分页/options | `src/repo/query.rs`、`src/repo/client.rs` | `SqlFilter`（`eq`/`keyword`/`raw`/`where_sql`）、`ClientFilter`、`list_clients_page`、`list_clients_options` | T01 | Client 关键词/类型过滤、`COUNT`、`LIMIT/OFFSET`、options 字段测试通过 | 设计 5.1、5.2 |
| T03 | OP 分页/options，列表裁剪大字段 | `src/repo/op.rs` | `OpFilter`、`list_ops_page`、`list_ops_options` | T02 | 列表不含 `content/workspace/inputs/outputs`；options 仅 `opId/name/type/version` | 设计 5.3 |
| T04 | Workflow 分页/options，`needsUpdate` 分页前过滤 | `src/repo/workflow.rs` | `WorkflowFilter`、`list_workflows_page`、`list_workflows_options` | T02 | `needsUpdate=true/false` 的 `total` 与项一致；`nodeCount/inputCount/outputCount` 正确 | 设计 5.4 |
| T05 | Job 分页/options，CTE 派生字段 + 批量 `lastRun` | `src/repo/job.rs` | `JobFilter`（含 `enabled`）、`list_jobs_page`、`list_jobs_options`、`last_runs_by_ids` | T02 | `targetName`、`needsUpdate` 正确；`lastFailed`/`enabled` 过滤生效；`lastRun` 批量查询无 N+1 | 设计 5.5 |
| T06 | Runs `RunFilter`、分页摘要、导出全量、失败步骤批量、重试上下文批量 | `src/repo/run.rs` | `RunFilter`、`list_runs_page`、`list_runs_filtered`、`failed_steps_by_run_ids`、`retry_context_by_ids` | T02 | 列表无 `steps`；`failedStep` 正确；导出与列表同口径；虚拟 Run 不匹配 `version`；`canRetry` 不逐条查 Workflow/Job | 设计 5.6 |
| T07 | 五个列表 handler + options 路由 | `src/api/client.rs`、`op.rs`、`workflow.rs`、`job.rs`、`run.rs`、`mod.rs` | 五个分页 handler、四个 options handler、路由注册 | T03、T04、T05、T06 | 五个列表响应 `{items,total,page,pageSize}`；options 路由不被 `/:id` 捕获；错误码符合设计 4.5 | 设计 4、6.3 |
| T08 | 补索引并接入启动初始化 | `resource/schema.sql`、`src/daemon.rs` | `idx_*_created`、`idx_runs_job_created`、`idx_runs_list_order`、`idx_steps_run_status` | T02 | 启动已有库时索引幂等创建；`EXPLAIN` 命中索引；无大表全扫描 | 设计 5.8、11 |
| T09 | 新建前端通用列表控制器 | `resource/ui/list-page.js`、五个页面引入 | `ListPage.create`、请求序列号、分页、`emptyPagePolicy`、错误态 | T07 | 控制器单测/联调用例通过；旧请求被丢弃；管理列表空页回退一页，Runs 空页收敛最后一页，均只重试一次 | 设计 6.1 |
| T10 | `api.js` 改 options/详情缓存 | `resource/ui/api.js` | options 缓存、详情缓存、派生字段优先服务端、`pathname` 去 query | T07 | 列表请求不再 refill 全量；带 query 的 options 请求能正确 refill；`targetName/lastRun/canRetry/failedStep` 优先服务端字段 | 设计 6.3 |
| T11 | Client 页面改造 | `resource/ui/client.html` | `clientList` 状态、服务端搜索/分页 | T09、T10 | 删除 `allClients` / `fetchedClients` / `slice`；请求带 `page/pageSize/keyword`；如新增类型筛选再带 `type` | 设计 6.2 |
| T12 | OP 页面改造 | `resource/ui/op.html` | `opList` 状态、详情按 ID 拉取 | T09、T10 | 列表只渲染当前页；列表不依赖 `inputs/outputs`；详情请求正确 | 设计 6.2 |
| T13 | Workflow 列表改造 | `resource/ui/workflow.html` | `workflowList` 状态、chip 接 `filterChanged`、列表/编辑器分离 | T09、T10 | 列表分页/筛选走服务端；`selectWfChip` 传 `needsUpdate`；编辑器入口按 `workflowId` 打开 | 设计 6.2 |
| T14 | Job 页面改造 | `resource/ui/job.html` | `jobList` 状态、chip 接 `filterChanged`、options 下拉、选择 OP 拉详情 | T09、T10 | 列表用服务端 `targetName/lastRun`；`selectJobChip` 传 `needsUpdate/lastFailed`；下拉不请求管理列表全量；选择 OP 后先 `ensureOpDetail` 再渲染入参 | 设计 6.2、6.6 |
| T15 | Runs 页面改造 | `resource/ui/index.html` | `runsList` 状态、刷新、收敛、导出条数 | T09、T10 | 自动/手动刷新保持 `page/pageSize` 与筛选；`emptyPagePolicy='last'`；旧响应丢弃；Run ID 不变只 patch；导出用 `total` | 设计 6.5 |
| T16 | Workflow 编辑器 OP 库与拖拽 | `resource/ui/workflow.html`、`api.js` | `opLibList`、服务端搜索/翻页、拖拽后 `ensureOpDetail`、编辑器预取 | T09、T10、T13 | 首次 1000/页；搜索 `page=1`；拖拽生成完整 `bindings`；节点详情不依赖当前页 | 设计 6.4 |
| T17 | CLI 增加带 query 的 GET | `src/cli/http.rs` | `ApiClient::get_query` | T07 | query 编码正确；空值不拼接；错误含 path/状态码 | 设计 7.1 |
| T18 | CLI 列表分页与快照循环 | `src/cli/commands/entity.rs`、`runs.rs`、`snapshot.rs` | `fetch_all_pages`、快照 `total` 校验、终端目标页 | T17 | 1000/页循环；累计条数等于 `total`；无 `--page` 只展示第 1 页（entity 10 / runs 20）；除 `--all` 外不展示快照全量；快照序号稳定 | 设计 7.2 |
| T19 | CLI 名称解析改 options | `src/cli/resolve.rs` | `resolve_entity` 快照优先 + options 精确匹配 | T17 | 快照命中不请求；未命中走 options；歧义/不存在报错；不拉全量 | 设计 7.3 |
| T20 | 后端单元/Repo/API 测试 | `src/tests/**`、`tests/**` | 分页、过滤、派生字段、路由、执行计划测试 | T07、T08 | `test-case.md` 中 TC-API、TC-REPO、TC-PERF 通过 | 设计 14.1 |
| T21 | UI 测试更新与新增 | `tests/ui/**` | 五页、Runs 刷新、OP 库、拖拽、深链用例 | T11~T16 | `test-case.md` 中 TC-UI 全部通过；既有分组回归通过 | 设计 14.1 |
| T22 | CLI 集成测试 | `tests/cli/**` | 列表参数、快照、名称解析、JSON 字段用例 | T18、T19 | `test-case.md` 中 TC-CLI 全部通过 | 设计 14.1 |
| T23 | 接口/CLI 文档同步 | `docs/**`、接口文档、CLI 文档 | `pageSize` 契约、options、错误码、CLI 输出 | T07、T18 | 文档不再把 `page_size` 作为有效参数；错误码与实现一致 | 设计 13 |
| T24 | 全量回归与审核收敛 | 全仓库 | 回归记录、`validation.md` 闭环 | T20~T23 | `cargo test`、UI 分组、CLI 集成、`EXPLAIN` 全通过；连续 3 次审核无问题 | 设计 14、15 |

## 3. 任务粒度

- 每个任务在一轮内完成，涉及文件不超过 3 个主要模块。
- 每个任务能独立验证，验证命令或测试用例写在“完成判据”中。
- 每个任务能单独回滚；跨任务共享的 `paging.rs`、`query.rs`、`list-page.js` 先落地，后续任务只增量修改。
- 不把“前端五个页面”合成一个任务；每个页面单独可回滚。
- 不把“后端五个列表”合成一个任务；每个 repo/handler 按资源拆分。

## 4. 实现顺序与依赖

### 4.1 关键路径

```text
T01 → T02 → T03/T04/T05/T06 → T07 → T08
                              ↓
                             T09 → T10 → T11/T12/T13/T14/T15 → T16
                                                              ↓
T17 → T18/T19 → T20/T21/T22/T23 → T24
```

### 4.2 串行与并行

| 阶段 | 串行 | 可并行 |
| --- | --- | --- |
| 后端基础 | T01 → T02 | T03、T04、T05、T06、T08 在 T02 后并行 |
| 后端接口 | T07 | 无（依赖四个 repo） |
| 前端基础 | T09 → T10 | 无 |
| 前端页面 | 无 | T11、T12、T13、T14、T15 在 T10 后并行 |
| 编辑器 | T16 | 依赖 T09、T10、T13 |
| CLI | T17 → T18/T19 | T18、T19 在 T17 后并行 |
| 测试 | 无 | T20、T21、T22、T23 在对应实现完成后并行 |
| 收敛 | T24 | 无 |

### 4.3 外部依赖

- 后端服务可启动，SQLite 可写。
- 前端静态资源由后端嵌入或本地静态服务提供。
- Playwright 测试环境可用。
- CLI 可连接本地后端。
- 不需要新增第三方依赖；`rusqlite` bundled 自带 JSON1 与窗口函数。

## 5. 完成判据与验证

| 任务 | 验证命令/用例 | 通过标准 |
| --- | --- | --- |
| T01 | `cargo test paging`；`grep -r "list_json(" src` | 分页单测通过；无旧函数调用 |
| T02 | `cargo test repo::client`；TC-REPO-001 | Client 过滤/分页/options 通过 |
| T03 | `cargo test repo::op`；TC-API-008 | 字段裁剪正确 |
| T04 | `cargo test repo::workflow`；TC-API-009 | `needsUpdate` 过滤正确 |
| T05 | `cargo test repo::job`；TC-API-010/011、TC-REPO-005/006 | 派生字段与批量 `lastRun` 正确 |
| T06 | `cargo test repo::run`；TC-API-012~015、TC-REPO-007/008/011 | 过滤矩阵、`failedStep`、导出同口径、重试上下文批量 |
| T07 | `cargo test api`；TC-API-001~020 | 五列表与 options 全部通过 |
| T08 | `EXPLAIN QUERY PLAN`；TC-PERF-001~003 | 命中索引，无大表全扫描 |
| T09 | Playwright 控制器用例；TC-UI-001~005 | 请求序列号、分页、空页回退、错误态通过 |
| T10 | `grep` 全量 refill；TC-UI-006/008/022 | 列表请求不再 refill；带 query options 正确 refill；派生字段优先服务端 |
| T11 | TC-UI-001~005 | Client 页面通过 |
| T12 | TC-UI-006 | OP 页面通过 |
| T13 | TC-UI-007 | Workflow 列表通过 |
| T14 | TC-UI-008、TC-UI-017、TC-UI-021 | Job 页面、下拉与选择 OP 拉详情通过 |
| T15 | TC-UI-009~013、TC-UI-018~020 | Runs 刷新/收敛/导出通过 |
| T16 | TC-UI-014~016 | OP 库、拖拽、预取通过 |
| T17 | `cargo test cli::http` | query 编码通过 |
| T18 | TC-CLI-001~005、TC-CLI-010 | 分页与快照通过 |
| T19 | TC-CLI-006~008 | 名称解析通过 |
| T20 | TC-API、TC-REPO、TC-PERF | 全部通过 |
| T21 | TC-UI、TC-REG-002 | 全部通过 |
| T22 | TC-CLI、TC-REG-004 | 全部通过 |
| T23 | TC-REG-005 | 文档检查通过 |
| T24 | TC-REG-001~006、`cargo test`、UI 分组、CLI 集成 | 全部通过；审核连续 3 次无问题 |

## 6. 回退与风险

| 任务 | 可能阻塞 | 降级方案 | 回滚检查点 |
| --- | --- | --- | --- |
| T01 | 旧测试断言 `list_json` | 先改测试再删函数；不保留双函数 | 分页单测通过后提交 |
| T02 | `SqlFilter` 参数顺序错 | 用 repo 单测固定 SQL 结果；参数绑定统一由构造器生成 | Client 分页测试通过 |
| T03 | OP 列表裁剪导致页面缺字段 | 先改 OP 页面按详情取字段，再裁剪列表 | OP 页面详情用例通过 |
| T04 | `needsUpdate` 子查询慢 | 先补索引；仍慢则拆批量查询，但必须分页前过滤 | `EXPLAIN` 通过 |
| T05 | Job CTE 复杂度高 | 保留 CTE；若 SQLite 版本不支持窗口函数，改用相关子查询 | Job 列表测试通过 |
| T06 | `failedStep` 窗口函数不可用 | 改用相关子查询取最后一条；语义不变 | Runs 列表测试通过 |
| T07 | options 路由被 `/:id` 捕获 | 调整路由注册顺序；用 TC-API-017 验证 | options 测试通过 |
| T08 | 索引创建影响启动 | `CREATE INDEX IF NOT EXISTS` 幂等；失败只记录不阻断启动 | 启动测试通过 |
| T09 | 五页改造互相影响 | 控制器独立文件；每页单独接入、单独回滚 | 控制器用例通过 |
| T10 | `api.js` 缓存语义变化导致旧页面异常 | 保留函数名，按页逐步切换；旧页面未改完前不改列表 refill | 每页切换后跑该页用例 |
| T11~T15 | 页面删除全量状态引发连锁 | 每页单独提交；保留旧 DOM 结构，只换数据源 | 每页用例通过 |
| T16 | 拖拽异步导致用户体验中断 | 详情缓存；加载中提示；失败不创建节点 | 编辑器用例通过 |
| T17 | query 编码与后端解析不一致 | 用 `form_urlencoded` 标准编码；CLI 集成测试校验 | query 单测通过 |
| T18 | 快照循环请求过多 | 1000/页；总数为 0 直接返回；失败保留旧快照 | 快照测试通过 |
| T19 | options 名称不唯一 | 返回歧义错误，提示用 ID；不随机选 | 解析测试通过 |
| T20~T22 | 测试依赖全量列表 | 测试辅助改 `pageSize=1000` 或逐页聚合；不假设一次返回全部 | 分组测试通过 |
| T23 | 文档残留 `page_size` | 全仓库 grep；只保留“不兼容旧参数”的说明 | TC-REG-005 通过 |
| T24 | 审核发现问题 | 按 `validation.md` 修复，上游先改；连续 3 次无问题才结束 | 审核记录 |

## 7. 范围排除

- 不改造执行历史三个 tab 的分页实现、默认值、上限和响应结构。
- 不把 Runs 导出改成分页导出。
- 不引入游标分页、虚拟滚动、前端构建链。
- 不使用 `localStorage`、`sessionStorage`、URL 参数恢复列表状态。
- 不新增数据库业务表；只补索引。
- 不保留旧 `page_size` 兼容别名。
- 不改变现有权限模型和鉴权方式。
- 不新增第三方依赖。

## 8. 追溯关系

| 里程碑 | proposal 目标 | design 章节 | 主要验收 |
| --- | --- | --- | --- |
| M1 | 目标 1、3、4、5；第 13 章后端约束 | 4、5、11 | AC-01~06、AC-17、AC-23 |
| M2 | 目标 1、2、7；第 7 章页面行为 | 6.1~6.3、6.5 | AC-07~16 |
| M3 | 目标 5；第 10 章 Workflow 编辑器 | 6.4 | AC-18~20 |
| M4 | 目标 1；第 12 章 CLI | 7 | AC-21、AC-22、AC-24 |
| M5 | 第 14、15 章验收与测试 | 14、15 | AC-25~27 |

### 8.1 设计要点覆盖

| 设计要点 | 任务 |
| --- | --- |
| 统一分页模块 | T01 |
| SQL 过滤构造器 | T02 |
| Client/OP/Workflow/Job/Runs 分页 | T02~T06 |
| options 接口 | T03~T07 |
| Job CTE 派生字段 | T05 |
| Runs `failedStep`/`canRetry` | T06、T07 |
| 索引与事务 | T08 |
| 前端 `list-page.js` | T09 |
| `api.js` 缓存 | T10 |
| 五个页面改造 | T11~T15 |
| Workflow 编辑器 OP 库/拖拽 | T16 |
| CLI `get_query` | T17 |
| CLI 快照循环 | T18 |
| CLI 名称解析 | T19 |
| 测试与文档 | T20~T24 |

### 8.2 无任务承接的设计内容

无。`design.md` 的每个设计要点均有 T01~T24 对应任务。
