# 优化界面展示 —— 测试用例

- 需求目录：`docs/202612/20261205-2257_优化界面展示/`
- 关联文档：`proposal.md`、`design.md`
- 编写日期：2026-12-06

> 本文只覆盖本次改动的集成/端到端测试；字段与接口细节以 `design.md` 为准。

---

## 1. 测试环境与准备

| 项 | 说明 |
|---|---|
| 后端 | `cargo run` 或 release 二进制，临时 runDir（`-c <tmp>`），端口独立（如 79xx） |
| 前端 | `--static F:\project\workflow\resource\ui` |
| 数据库 | 临时 `data.db`；测试前可插入固定 fixtures |
| 浏览器 | Playwright（沿用 `tests/ui/conftest.py`） |
| 时间 | 使用固定毫秒时间戳，避免依赖当前时间 |

### 1.1 建议 fixtures

| 名称 | 内容 |
|---|---|
| JOB-A | 持久 Job，名称“夜间构建”，有 12 条运行记录（含 success/failed/running/waiting） |
| WF-A | Workflow，被 JOB-A 与单次运行调用过 |
| OP-A | 被 WF-A 调用，同一 run 内存在 `activationSeq=1/2`、`retrySeq=1/2` 的多条 step 记录 |
| JOB-DEL | 已删除 Job 的历史运行，`job_name` 为快照名 |
| 旧库 | 无 `job_name` 列的 `job_runs` 表，含持久运行与虚拟运行 |

---

## 2. 接口测试

### 2.1 Job 历史

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-API-JOB-001 | JOB-A 有 12 条运行 | `GET /api/jobs/{id}/runs?page=1&pageSize=5` | 200；`items.length=5`；`total=12`；`page=1`；`pageSize=5` |
| TC-API-JOB-002 | 同上 | `page=3&pageSize=5` | 200；`items.length=2`；顺序与第 1、2 页不重叠 |
| TC-API-JOB-003 | 含 waiting 记录（`started_at_ms=NULL`） | 请求第 1 页 | waiting 行按 `created_at_ms` 参与排序；`startedAtMs=null` |
| TC-API-JOB-004 | 空历史 Job | 请求第 1 页 | 200；`items=[]`；`total=0` |
| TC-API-JOB-005 | 存在 `job_name` 快照 | 请求任意页 | 返回项 `jobKind=persistent`，`jobName` 等于快照，不随 jobs 表改名变化 |
| TC-API-JOB-006 | Job 不存在 | `GET /api/jobs/not-exist/runs` | 404；`code=JOB_NOT_FOUND` |

### 2.2 Workflow 历史

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-API-WF-001 | WF-A 有 8 条运行，其中 3 条单次运行、5 条 Job 运行 | 请求第 1 页 | 200；`total=8`；Job 运行 `jobKind=persistent` 且 `jobName` 为快照名；单次运行 `jobKind=virtual` 且 `jobName` 为 Workflow 名称 |
| TC-API-WF-002 | 另有其他 Workflow 的运行 | 请求 WF-A 第 1 页 | 只返回 `target_kind='workflow' AND target_id=WF-A` 的记录 |
| TC-API-WF-003 | Workflow 不存在 | 请求 | 404；`code=WORKFLOW_NOT_FOUND` |

### 2.3 OP 历史（step 粒度）

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-API-OP-001 | OP-A 在 3 个 run 中被调用，共 5 条 step 记录 | 请求第 1 页 | 200；`total=5`；`items.length=5`；每项含 `runId/jobKind/jobName/stepId/activationSeq/retrySeq/stepStatus` 及设计 §5.4 的 `run*`/`step*` 字段 |
| TC-API-OP-002 | 同一 run 内 OP-A 执行 2 次（activation 1/2） | 请求 | 返回 2 行，`activationSeq` 分别为 2、1（倒序） |
| TC-API-OP-003 | 同一 step 有 retry 2 次 | 请求 | 返回 2 行，`retrySeq` 倒序；`stepStatus` 分别正确 |
| TC-API-OP-004 | 某 step 尚未开始（`started_at_ms=NULL`） | 请求 | `stepStartedAtMs=null`；按 `created_at_ms` 参与排序 |
| TC-API-OP-005 | OP 不存在 | 请求 | 404；`code=OP_NOT_FOUND` |
| TC-API-OP-006 | OP 在单次 OP 运行中被调用 | 请求 | `jobKind=virtual`；`jobName` 为 OP 名称；`runId` 可跳转 OP 执行详情 |

### 2.4 分页参数校验

| 编号 | 步骤 | 期望 |
|---|---|---|
| TC-API-PAGE-001 | `page=0` | 400；`code=VALIDATION_ERROR` |
| TC-API-PAGE-002 | `page=-1` | 400；`code=VALIDATION_ERROR` |
| TC-API-PAGE-003 | `pageSize=0` | 400；`code=VALIDATION_ERROR` |
| TC-API-PAGE-004 | `pageSize=101` | 400；`code=VALIDATION_ERROR` |
| TC-API-PAGE-005 | `page=9999`（超出末页） | 200；`items=[]`；`total` 不变 |
| TC-API-PAGE-006 | 不传 `page/pageSize` | 200；默认 `page=1`、`pageSize=5` |
| TC-API-PAGE-007 | `page=abc` | 400；`code=VALIDATION_ERROR` |

---

## 3. 数据迁移与快照测试

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-MIG-001 | 旧库 `job_runs` 无 `job_name` | 启动服务 | 列已补齐；服务正常启动 |
| TC-MIG-002 | 旧库持久运行，对应 Job 仍存在 | 启动服务 | 该行 `job_name` 回填为当前 Job 名 |
| TC-MIG-003 | 旧库持久运行，对应 Job 已删除 | 启动服务 | 该行 `job_name` 回填为 `job_runs.name` |
| TC-MIG-004 | 旧库单次 OP/Workflow 虚拟运行 | 启动服务 | `job_name` 回填为对象名称（`target_name`） |
| TC-MIG-005 | 已迁移库再次启动 | 重启服务 | 不重复覆盖已有 `job_name`，数据不变 |
| TC-MIG-006 | 新库 | 首次启动 | `schema.sql` 直接建出 `job_name` 与两个新索引 |
| TC-MIG-007 | 旧库持久运行，`job_name` 为空字符串 | 启动服务 | 空字符串被回填为当前 Job 名或 `job_runs.name` |
| TC-MIG-008 | 旧库虚拟运行，Job 已删除后的 rerun/retry | 启动服务 | `job_name` 保持 `NULL` |
| TC-ENG-001 | 创建持久 Job 运行 | 调 `create_run_for_job` | `job_runs.job_name` = 当时 Job 名 |
| TC-ENG-002 | 创建单次 OP / Workflow 运行 | 调 `create_virtual_run` | `job_name` = 对象名称 |
| TC-ENG-003 | Job 运行后改名 | 再次创建运行 | 新运行使用新名；旧运行快照不变 |
| TC-ENG-004 | Job 已删除后重跑其历史运行 | 调 `run_rerun` | 创建 `jobKind=virtual` 的运行，`job_name IS NULL` |

---

## 4. 页面与交互测试

### 4.1 Job 管理页

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-UI-JOB-001 | 打开 Job 列表 | 查看表头 | 无 `Target` 列；存在 `最近运行时间`，位于“最近运行结果”之后 |
| TC-UI-JOB-002 | JOB-A 有最近运行 | 查看列表行 | `最近运行时间` 等于 `lastRun.startedAtMs` 格式化值；与“最近运行结果”同一条运行 |
| TC-UI-JOB-003 | 最新运行为 waiting（未开始） | 查看列表行 | `最近运行时间` 显示 `-` |
| TC-UI-JOB-004 | 无任何运行 | 查看列表行 | 最近运行时间与最近运行结果均显示 `-` |
| TC-UI-JOB-005 | 展开任一行 | 观察 | 出现 `详情` / `执行历史` 标签，默认 `详情`；详情内容与改动前一致 |
| TC-UI-JOB-006 | 展开后切到执行历史 | 观察网络请求 | 发出 `GET /api/jobs/{id}/runs?page=1&pageSize=5`，不是全量 `/api/runs` |
| TC-UI-JOB-007 | 历史 12 条 | 点击第 2 页 | 请求 `page=2`；渲染 5 行；页码/总数正确 |
| TC-UI-JOB-008 | 切走再切回执行历史 | 观察网络请求 | 再次发起 `page=1` 请求（不使用缓存） |
| TC-UI-JOB-009 | 历史含 waiting/running/terminating | 查看结果列 | 三种状态徽标与颜色均正确 |
| TC-UI-JOB-010 | 切到执行历史 | 查看表头 | 历史列严格为：开始时间、触发方式、结果、耗时、操作，无多余列 |
| TC-UI-JOB-011 | 历史含 manual/schedule/retry | 查看触发方式列 | 分别显示手动/定时/重试 |
| TC-UI-JOB-012 | Job 搜索框输入 Target 名称 | 搜索 | 仍能匹配该 Job，Target 列不展示 |
| TC-UI-JOB-013 | Job 无任何运行记录 | 切执行历史 | 显示“暂无执行记录”，不渲染数据行 |

### 4.2 Workflow 管理页

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-UI-WF-001 | 展开 Workflow | 观察 | 详情/执行历史标签；默认详情；详情内容与改动前一致 |
| TC-UI-WF-002 | 历史含 Job 运行与单次运行 | 切执行历史 | Job 运行显示快照名；单次运行显示 Workflow 名称；历史列严格为 Job 名称、开始时间、结果、耗时、操作 |
| TC-UI-WF-003 | 历史 8 条 | 翻页 | 每页 5 条，第 2 页 3 条；倒序正确 |
| TC-UI-WF-004 | 切标签 | 观察请求 | 每次切到执行历史都重新请求，无缓存 |
| TC-UI-WF-005 | 持久运行 `jobName=null`、`jobKind=persistent` | 切执行历史 | Job 名称显示 `-`，不显示“单次执行” |
| TC-UI-WF-006 | JOB-DEL 已删除，其历史 Run 的 target 为 WF-A | 打开 WF-A 执行历史 | 该行 Job 名称仍显示 JOB-DEL 快照名 |

### 4.3 OP 管理页

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-UI-OP-001 | 展开 OP | 观察 | 详情/执行历史标签；默认详情；详情内容与改动前一致 |
| TC-UI-OP-002 | OP 在多个 run / 多次执行 | 切执行历史 | 每个 step 执行一行；同一 run 多次执行出现多行；历史列严格为 Job 名称、开始时间、结果、耗时、操作 |
| TC-UI-OP-003 | 某 step 有 retry | 查看行 | 开始时间/结果/耗时取该 step 记录，不是 Run 级字段 |
| TC-UI-OP-004 | 历史 11 条 | 翻页 | 5/5/1 三页；页码与总数正确 |
| TC-UI-OP-005 | 切标签 | 观察请求 | 每次切到执行历史都请求 `/api/ops/{id}/runs`，page=1 |
| TC-UI-OP-006 | 持久运行 `jobName=null`、`jobKind=persistent` | 切执行历史 | Job 名称显示 `-`，不显示“单次执行” |
| TC-UI-OP-007 | JOB-DEL 已删除，其历史 Run 调用过 OP-A | 打开 OP-A 执行历史 | 该行 Job 名称仍显示 JOB-DEL 快照名 |

### 4.4 异常与竞态

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-UI-ERR-001 | 服务端返回 500 | 切执行历史 | 历史区显示错误信息 + “重试”，详情区正常 |
| TC-UI-ERR-002 | 对象已删除 | 切执行历史 | 显示“对象不存在或已删除”，页面不崩溃 |
| TC-UI-ERR-003 | 快速连续切换两个对象的历史标签 | 观察渲染 | 只渲染最后选中对象的数据，旧响应不覆盖 |
| TC-UI-ERR-004 | 快速点击下一页多次 | 观察 | 分页按钮加载期间禁用；最终页与最后一次点击一致 |
| TC-UI-ERR-005 | mock 接口返回空 `items` 且 `total>0` | 切执行历史 | 显示空态并保留总数，不自动回退上一页；分页边界按钮仍正确 |
| TC-UI-STATUS-001 | 三页历史分别含 waiting/running/terminating | 切执行历史 | 三页的三种状态徽标与颜色均正确 |

### 4.5 运行历史列表点击范围

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-UI-RUN-001 | 运行历史有数据 | 点击非名称单元格（如 Target / 状态 / 时间） | 不进入执行详情，仍停留在运行历史列表 |
| TC-UI-RUN-002 | 同上 | 点击名称链接 | 进入对应 OP / Workflow 执行详情 |
| TC-UI-RUN-003 | 同上 | 查看行与名称样式 | 行不显示 `cursor:pointer`；名称链接显示 `cursor:pointer` |

---

## 5. 深链与“查看”跳转

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-LINK-001 | Job 历史有一行 | 点击“查看” | 当前标签打开 `index.html?runId=...`；进入对应 OP 或 Workflow 运行详情 |
| TC-LINK-002 | Workflow 历史有一行 | 点击“查看” | 打开对应 Workflow 执行详情 |
| TC-LINK-003 | OP 历史某行有 stepId/activation/retry | 点击“查看” | 打开所属 Run 详情，并选中该 step 的指定执行记录 |
| TC-LINK-004 | 同一 step 有 retry 1/2 | 分别查看 retry=1 与 retry=2 | 两次选中的记录不同且正确 |
| TC-LINK-005 | 深链 `runId` 不存在 | 直接访问 URL | 提示“运行记录不存在”，回到运行历史列表 |
| TC-LINK-006 | 深链 `stepId` 不存在 | 直接访问 URL | Run 详情正常打开，选中该 Run 的默认（最新）step 记录 |
| TC-LINK-007 | 深链参数完整（含 activationSeq/retrySeq） | 刷新页面 | 仍定位到同一 Run / step 执行记录 |
| TC-LINK-008 | OP 单次运行历史 | 点击“查看” | 进入 OP 执行详情（不是 Workflow 详情） |
| TC-LINK-009 | 深链 `stepId` 存在但 `activationSeq/retrySeq` 不匹配 | 直接访问 URL | Run 详情正常打开，选中该 step 的最新记录 |
| TC-LINK-010 | 三个管理页执行历史 | 检查“查看”元素 | 均为 `<a href>`；Job/Workflow 的 `href` 含 `runId`，OP 还含 `stepId/activationSeq/retrySeq`；左键当前窗口打开 |
| TC-LINK-011 | 运行历史页名称列 | 检查名称元素并点击 | 名称为 `<a href="index.html?runId=...">`；左键当前窗口进入对应 Run 详情，右键可新窗口打开 |
| TC-LINK-012 | Workflow 详情画布有 OP 节点 | 点击该节点 | URL 补上 `stepId` 与该节点当前记录的 `activationSeq/retrySeq`；页面不刷新 |
| TC-LINK-013 | 节点详情同一 step 有多条执行记录 | 切换“第 N 次执行” | URL 的 `activationSeq/retrySeq` 同步更新；刷新后仍选中该记录 |

---

## 6. OP / Workflow 执行详情布局

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-OPD-001 | OP Run `name=single-op`，目标 OP 为 OP-A | 打开 OP 执行详情 | 标题为 `执行详情: OP-A(single-op)` |
| TC-OPD-002 | 无对应 Run（异常入口） | 打开 OP 执行详情 | 标题括号内显示 `-` |
| TC-OPD-003 | 打开任一 OP 执行详情 | 查看标题行 | 执行历史下拉框紧跟标题、间距约 2 字符；原“执行历史”独立区块不存在 |
| TC-OPD-004 | 打开 OP 执行详情 | 查看入参、正文 | 两个区块默认折叠，图标为 `▶` |
| TC-OPD-005 | 入参、正文均折叠 | 分别点击两个图标 | 各自独立展开/折叠，图标在 `▶/▼` 间切换，互不影响 |
| TC-OPD-006 | 入参或正文已展开 | 切换“第 N 次执行” | 两个区块恢复折叠，内容更新为所选记录 |
| TC-OPD-007 | 输出内容短于 420 | 查看输出区 | 按实际内容高度渲染，不强制 420 |
| TC-OPD-008 | 输出内容长于 420 | 查看输出区 | 容器高度 420，内部出现纵向滚动条；正文最大高度仍为 280 |
| TC-OPD-009 | Workflow 某 OP 节点在本 Run 无 StepRecord | 查看画布 | 节点置灰，鼠标为不可点击，点击不打开 OP 执行详情 |
| TC-OPD-010 | 有 StepRecord 的节点 | 查看画布 | 保持原状态配色且可点击 |
| TC-OPD-011 | OP `vop0` 的同一 step 有 retry 1/2 两条记录 | 打开 OP 详情并切换“第 N 次执行” | 开始/结束时间随选中记录变化，均为 `YYYY-MM-DD HH:mm:ss` |
| TC-OPD-012 | Workflow `r00` 有 Run 级起止时间 | 打开 Workflow 详情 | 开始/结束时间分别等于 `run.startedAtMs`、`run.finishedAtMs` 的格式化值 |
| TC-OPD-013 | OP waiting 记录或 Workflow 未开始 Run | 打开详情 | 缺失的开始/结束时间均显示 `-` |
| TC-OPD-014 | 任一执行详情 | 查看 `info-grid` | 字段顺序为状态、耗时、开始时间、结束时间、工作区 |

---

## 7. Workflow 画布展示

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-WFC-001 | Workflow 含 Start/OP/End，节点总宽小于容器 | 打开列表行内查看详情 | 画布宽度等于 `.dc-scroll` 可用宽度，无水平滚动条；右侧 260px 节点配置面板完整可见 |
| TC-WFC-002 | 将 End 节点坐标置于 x=1400 | 展开行内详情 | 画布宽度至少为 `1400 + End 节点宽度 + 24`，水平滚动条显示，可滚动到 End 节点 |
| TC-WFC-003 | 行内详情容器 | 读取高度 | `.detail-canvas` 高度为 400px |
| TC-WFC-004 | 节点最大 y 坐标小于 330 | 展开行内详情 | 画布高度为 400px；容器不因节点少而缩水 |
| TC-WFC-005 | 节点 y=700 | 展开行内详情 | 画布高度大于 400px，容器仍为 400px；垂直滚动条显示并可拖动到最下节点 |
| TC-WFC-006 | 编辑页 1680 视口 | 打开编辑器 | 容器高度 600px；画布宽≥`.dag-scroll` 可用宽度×1.5、高=832px；水平/垂直滚动条均显示；右侧 320px 节点详情面板完整可见 |
| TC-WFC-007 | 编辑页收窄到 1000 视口 | 打开编辑器 | 画布仍至少覆盖全部节点且保留 1.5× 宽、832px 高预设；水平/垂直滚动条显示；右侧面板仍为 320px，画布不覆盖面板 |
| TC-WFC-008 | 行内详情 / 编辑页 | 拖动滑块、点击滚动条轨道 | 水平与垂直滚动位置同步变化，滑块尺寸与内容比例一致 |
| TC-WFC-009 | 编辑页节点面板从 320px 拖到 480px | 释放鼠标 | 画布按新的 `.dag-scroll` 宽度重算 1.5× 预设，横向滚动条同步更新 |
| TC-WFC-010 | 改变窗口宽度 | 等待 120ms 以上 | 画布宽高与滚动条自动重算，无节点被裁切 |
| TC-WFC-011 | 编辑页 1920 视口，OP 节点初始 x=300 | 拖动节点到 x>原 `.dag-scroll` 宽度 | 节点可拖到原容器边界之外，不被旧边界截停；松手后节点位置保留 |
| TC-WFC-012 | 编辑页高节点/多节点场景 | 查看纵向滚动条 | 容器高度仍为 600px；纵向可滚动到最下节点，画布不被裁切 |

---

## 8. 回归测试

| 编号 | 内容 | 命令/方式 |
|---|---|---|
| TC-REG-001 | Rust 单测全量 | `cargo test` |
| TC-REG-002 | 现有 UI 集成用例 | `tests/ui` 全量（按现有分组执行） |
| TC-REG-003 | Job CRUD / 运行 / 导出 | 现有用例 + 手工冒烟 |
| TC-REG-004 | Workflow 画布、运行、重试 | 现有用例 + 手工冒烟 |
| TC-REG-005 | OP 执行、Client 测试 | 现有用例 + 手工冒烟 |
| TC-REG-006 | `GET /api/runs` 兼容性 | 响应仍包含原字段，新增 `jobName` 不破坏旧断言 |
| TC-REG-007 | Job 搜索仍匹配 Target 名称 | 搜索框输入 Target 名称，结果仍包含该 Job |

---

## 9. 通过标准

1. 第 2~7 节用例全部通过；
2. 第 8 节回归全绿；
3. 无 P1/P2 缺陷遗留；
4. 迁移用例在“旧库副本”上验证通过，未污染真实数据。

---

## 10. 补充（2026-12-11）

| 编号 | 前置 | 步骤 | 期望 |
|---|---|---|---|
| TC-OPD-015 | 打开 OP 新建或编辑界面 | 读取 `#contentArea` 的尺寸与样式 | 计算高度为 `540px`；`resize` 为 `none` |
| TC-OPD-016 | 在 OP 编辑区填入超过 540px 高度的脚本 | 查看控件 | 高度仍为 `540px`，`scrollHeight > clientHeight`，内部可纵向滚动 |
| TC-OPD-017 | OP 正文为 `line-1\r\nline-2\rline-3\nline-4` | 展开 OP 列表详情，查看“正文” | 单元格 `white-space` 为 `pre-wrap`；四行分别显示，不折叠为一行 |
| TC-OPD-018 | OP 正文仅使用 LF 换行 | 展开 OP 列表详情，查看“正文” | 按实际行显示，连续空格保留 |
| TC-OPD-019 | OP 执行快照分别使用 CRLF 与 LF | 打开 OP 执行详情，展开“正文” | `#opBodyBlock` 均按实际行显示 |
| TC-OPD-020 | 同一步骤有两条执行记录，正文不同 | 切换“第 N 次执行” | 正文随记录切换，不停留在首次打开的正文 |
| TC-WFC-013 | Workflow 配置 2 组入参 + 2 组出参 | 展开行内查看详情 | `.dc-body` 高度为 `480px`；`.detail-canvas` 高度大于 `480px`；画布不被压缩 |
| TC-WFC-014 | Workflow 配置 15 组入参 + 15 组出参 | 展开行内查看详情 | `.dc-body` 仍为 `480px`；`.detail-canvas` 显著增高；画布可视区不为 0 |
| TC-WFC-015 | 15 组参数，End 节点 `y=700` | 在行内查看详情中滚动画布 | 画布高度不小于 `746px`；`.dc-vbar` 可拖动到最下节点；右侧面板仍为 `260px` |
| TC-WFC-016 | 15 组参数，窗口从 1680 收窄到 1000 | 展开行内查看详情 | `.dc-body` 仍为 `480px`；卡片高度随参数区调整；横向/纵向滚动仍可用 |
| TC-WFC-017 | Workflow 节点很少、参数只有 1 组 | 展开行内查看详情 | `.dc-body` 仍为 `480px`，不因内容少而收缩 |
| TC-EXEC-001 | Workflow End 节点 `y=700` | 打开执行详情 | `#execCanvas` 高度不小于 `746px`；`.exec-dag-scroll` 高度同步；End 节点完整可见、不被裁切 |
| TC-EXEC-002 | 执行详情 15 行入参 + 15 行出参 | 展开入参、查看出参和画布 | 入参/出参区只把画布往下推；`.exec-dag` 高度不因参数区变化而缩小；画布仍完整显示 |
| TC-EXEC-003 | Workflow 节点最大 `y` 小于 400 | 打开执行详情 | 画布高度不小于 `400px`；`.exec-dag` 高度不小于 `420px` |
| TC-EXEC-004 | Workflow 节点总宽超过容器 | 打开执行详情并拖动横向滚动条 | 画布宽度覆盖全部节点；横向滚动仍可用；不新增纵向滚动条 |

> 注：`TC-WFC-003`、`TC-WFC-004`、`TC-WFC-005` 的 `400px` 为历史口径，本次以 `TC-WFC-013` 起的 `480px` 口径为准；旧用例原文保留，不重编号。

## 增量 3（2026-12-14）：编辑器绑定同步、正文限高与复制按钮

| 编号 | 前置 | 步骤 | 预期 |
|---|---|---|---|
| TC-EDIT-001 | 新建工作流，节点 code 待绑定 | 入参表添加 `p_code`，观察绑定「Workflow 入参」下拉 | 下拉实时出现 `p_code`（代码用例 `test_tc_w5`） |
| TC-EDIT-002 | 已绑定 `workflow_input: p_code` | 删除入参行 | 下拉实时消失该选项 |
| TC-EDIT-003 | 绑定指向已删除入参 | 保存 workflow，查 API | 绑定回落 `{kind:'literal'}`，无悬空关系 |
| TC-EDIT-004 | 已有 workflow：入参 `p1` + code 字面量 | 切「Workflow 入参」不碰下拉，保存 node/workflow | API 为 `workflow_input/p1`；重开面板 radio 选中（代码用例 `test_tc_w6`） |
| TC-COPY-001 | OP 正文 20 行 | 行内查看详情点正文右上角 ⧉ | 剪贴板 CRLF 归一后与源一致、换行保留（`test_tc_cp1`） |
| TC-COPY-002 | OP 编辑器打开 | 正文 textarea 右上角 ⧉ | 剪贴板与编辑器文本一致（`test_tc_cp2`） |
| TC-COPY-003 | OP 执行详情（多行正文/输出） | 展开正文折叠区，分别点正文与输出 ⧉ | 剪贴板与源一致；输出源 `\r\n` 复制后归一为 `\n`（`test_tc_cp3`） |
| TC-OPD-021 | OP 正文 200 行 | 展开 OP 列表详情查看正文 | `.detail-content-scroll` maxHeight 480px；容器内滚动；末行完整渲染（`test_tc_o3`） |

> 注：TC-EDIT / TC-COPY / TC-OPD-021 为 2026-12-14 增量 3 新增，括号内为对应 Playwright 用例名；原用例编号不变。
