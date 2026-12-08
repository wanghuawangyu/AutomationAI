# 执行中的任务支持实时回显 —— Use Case

- 需求目录：`docs/202612/20261207-2346_执行中的任务支持实时回显/`
- 关联设计：`design.md`
- 输入基线：`proposal.md`《执行中的任务支持实时回显 —— 需求文档》

---

## 1. 参与者与系统边界

| 参与者 | 职责 |
|---|---|
| 操作者 | 在运行历史、OP 执行详情、Workflow 执行详情中查看任务状态与输出 |
| 前端页面 | 轮询接口、增量渲染、处理滚动、终态回退、刷新画布 |
| 实时输出 API | 校验参数、定位 StepRecord、读取结果文件、返回增量 |
| 执行引擎 | 写入 StepRecord、执行任务、写终态、清理结果目录 |
| 执行器 | 生成结果目录、启动包装脚本、汇总执行结果 |
| 包装脚本 | 执行用户脚本或外部 CLI，把 stdout/stderr 流式写入文件 |
| SQLite | 保存 Run、StepRecord、终态输出与状态 |

```plantuml
@startuml
left to right direction
actor "操作者" as User
rectangle "AI Automation" {
  usecase "查看运行中 OP 输出" as UC1
  usecase "查看 stderr" as UC2
  usecase "步骤结束后回退数据库" as UC3
  usecase "切换执行历史" as UC4
  usecase "从 Workflow 节点下钻" as UC5
  usecase "滚动跟随/不打断阅读" as UC6
  usecase "查看等待/未执行状态" as UC7
}
User --> UC1
User --> UC2
User --> UC3
User --> UC4
User --> UC5
User --> UC6
User --> UC7
@enduml
```

---

## 2. UC-01 查看运行中 OP 的实时输出

### 基本信息

- 参与者：操作者、前端页面、实时输出 API、执行器、包装脚本
- 触发：操作者打开一条 `running` 的 OP 执行详情
- 前置条件：
  - Run 与 StepRecord 已存在；
  - StepRecord 状态为 `running`；
  - 执行器已创建 `.ai_auto_result-*` 目录，或即将创建。

### 主流程

1. 操作者从运行历史或 Workflow 节点进入 OP 执行详情。
2. 前端停止上一条记录的轮询，重置 `stdoutOffset`、`stderrOffset`、`lastStream` 和输出容器。
3. 前端判断当前 StepRecord 为 `running`，显示“执行中，等待输出…”。
4. 前端立即请求 `GET /api/runs/{run_id}/steps/{step_id}/output`，携带当前 offset。
5. API 校验参数和记录，确认状态为 `running`，拼接结果目录。
6. API 读取 `stdout`、`stderr` 的增量片段，返回 `stdout`、`stderr`、下一组 offset、`hasMore`、`reset`、`status`。
7. 前端使用纯文本节点追加片段；stderr 加 `[stderr]` 标签与颜色。
8. 若 `hasMore=true`，前端立即续读；否则 1000ms 后再次请求。
9. 重复 4–8，直到步骤终态或用户离开页面。

### 异常流程

- 结果目录尚未创建：API 返回 `200` 空增量，前端保持“执行中，等待输出…”，下一轮继续。
- 单个文件尚未创建：该路为空，另一路正常返回。
- 读取 IO/权限失败：API 返回 `500`，前端保留现有内容，下一轮重试。
- 用户离开详情、切换记录或刷新页面：前端停止定时器并 abort 在途请求。

### 后置条件

- 输出容器持续显示任务执行过程中的 stdout/stderr；
- 不修改数据库、不持久化实时内容；
- 前端只保留一个实时会话和一个在途请求。

### 关联

- `design.md`《3.2 结果目录与文件路径》《4.4 增量读取算法》《7.3 轮询流程》

---

## 3. UC-02 查看 stderr 并与 stdout 合并展示

### 基本信息

- 参与者：操作者、前端页面、API
- 触发：执行中的脚本同时产生 stdout 和 stderr
- 前置条件：StepRecord 为 `waiting/running`，结果文件可读。

### 主流程

1. API 在同一响应中返回 `stdout` 与 `stderr` 两段增量。
2. 前端先追加 stdout 普通文本，再追加 stderr 危险色文本。
3. 首次出现 stderr 或从 stdout 切换到 stderr 时，插入 `[stderr]` 标签；连续 stderr 不重复插入。
4. 从 stderr 切回 stdout 时补换行，保证两段可区分。
5. 滚动策略按 UC-06 执行。

### 异常流程

- 两段都为空：不更新 DOM、不改变滚动位置。
- stderr 为空但 stdout 有内容：只追加 stdout。
- 输出内容包含 HTML/脚本：按纯文本处理，不解析为 HTML。

### 后置条件

- 操作者能在同一滚动容器中区分 stdout 与 stderr；
- 不承诺还原两路真实交错顺序，只保证单流内顺序与轮询批次顺序。

### 关联

- `design.md`《7.4 追加渲染》

---

## 4. UC-03 步骤结束后回退数据库并刷新状态

### 基本信息

- 参与者：操作者、前端页面、API、引擎、数据库
- 触发：步骤进入 `success/failed/timeout/cancelled` 终态
- 前置条件：前端正在轮询该步骤的实时输出。

### 主流程

1. 引擎执行完成，调用 `finish_step` 写入终态、`raw_output`、`error` 等字段。
2. 引擎随后清理 `.ai_auto_result-*` 目录。
3. 前端下一次轮询收到 `404 OUTPUT_NOT_FOUND`。
4. 前端立即停止定时器并 abort 在途请求。
5. 前端请求 `GET /api/runs/{run_id}`，获取最新 Run 与 StepRecord。
6. 前端更新 `RUNS`/`RUN_BY_ID`、状态徽标、耗时、开始/结束时间、执行历史下拉、入参/出参。
7. 前端将输出容器替换为数据库 `rawOutput` + `error`。
8. 若当前从 Workflow 节点进入，前端后台重建画布节点状态并重绘画布，不切换视图。
9. 前端不重启输出轮询。

### 异常流程

- 404 后数据库仍为 `running`（异常写入）：前端按数据库现状渲染，不额外补轮询；依赖现有恢复/终止机制收敛。
- `rawOutput` 与 `error` 都为空：显示“无输出”。
- `rawOutput` 与 `error` 相同：仍按两段展示，不自动去重。
- 404 表示 Run/Step 不存在：显示“未执行”或错误空态，不重试。

### 后置条件

- 输出内容与运行状态来自数据库；
- Workflow 画布节点颜色已更新；
- 不残留旧轮询和旧输出。

### 关联

- `design.md`《5 执行生命周期与清理》《7.6 404 后状态刷新》

---

## 5. UC-04 切换同一节点的执行历史

### 基本信息

- 参与者：操作者、前端页面、API
- 触发：操作者在 OP 详情下拉框选择“第 N 次执行”
- 前置条件：同一 `run_id + step_id` 存在多条 `activation_seq/retry_seq` 记录。

### 主流程

1. 前端读取下拉项对应的 `activationSeq`、`retrySeq`。
2. 前端停止当前轮询，abort 在途请求，记录切换前 `atBottom`，重置 offset、`lastStream`、输出容器。
3. 前端更新 URL 查询参数为当前三元组。
4. 若目标记录为 `running/waiting`：立即从 offset 0 开始实时轮询。
5. 若目标记录为终态：不发输出请求，直接渲染数据库 `rawOutput` + `error`。
6. 前端更新状态、耗时、入参、出参和输出。

### 异常流程

- 目标记录已不存在：显示空态，不启动轮询。
- 切换过程中旧请求返回：abort 后忽略，不能污染新记录容器。
- 记录为 `cancelled`：按终态处理，不显示为运行中。

### 后置条件

- 页面只展示当前选中记录；
- 旧记录的内容、offset、stderr 标签状态全部清除。

### 关联

- `design.md`《7.1 状态模型》《7.8 生命周期清理》

---

## 6. UC-05 从 Workflow 节点下钻查看实时输出

### 基本信息

- 参与者：操作者、Workflow 执行详情、OP 执行详情、API
- 触发：操作者在 Workflow 画布点击一个运行中的 OP 节点
- 前置条件：该节点有 StepRecord，且 `noRecord=false`。

### 主流程

1. 画布节点点击调用 `openOpDetail`，传入 `runId`、`workflowNodeId`、节点数据。
2. OP 详情按 `runId + stepId` 定位记录，进入实时轮询流程（UC-01）。
3. 操作者查看输出后点击“返回 Workflow 执行详情”。
4. 前端恢复 Workflow 画布；若期间步骤已结束，节点状态与颜色已刷新。

### 异常流程

- 节点无执行记录：保持置灰/不可点，不进入详情。
- 节点是 start/end：不进入 OP 详情。
- 直接通过 URL 打开 OP 详情且没有 Workflow 上下文：按普通 OP 详情处理，不做画布刷新。

### 后置条件

- Workflow 画布不直接渲染输出；
- OP 详情与 Workflow 详情共享同一 Run 状态；
- 返回画布时节点状态为最新。

### 关联

- `design.md`《7.7 Workflow 节点下钻》

---

## 7. UC-06 滚动跟随与阅读保护

### 基本信息

- 参与者：操作者、前端页面
- 触发：输出增量更新或终态全量更新
- 前置条件：输出容器可滚动。

### 主流程

1. 更新前计算 `atBottom = scrollHeight - scrollTop - clientHeight <= 8`。
2. 若 `atBottom=true`：更新后滚到 `scrollHeight`。
3. 若 `atBottom=false`：保持当前 `scrollTop`，不打断阅读。
4. 用户重新滚到底部后，下一轮增量更新恢复自动跟随。
5. 终态全量替换时，若原位置超出新内容最大滚动范围，则限制到新的最大值。

### 异常流程

- 容器不可滚动：滚动操作为无操作。
- 输出清空或 reset：更新前记录 `atBottom`；仅当 `atBottom=true` 时滚到底部，否则保持原 `scrollTop`（新内容不足时限制到最大可滚动值），不强制拉回。
- 执行历史切换：切换前记录 `atBottom`；清空后按上述 reset 规则处理，不无条件滚到底部。

### 后置条件

- 用户在底部时始终看到最新输出；
- 用户主动上滚时不被强制拉回。

### 关联

- `design.md`《7.5 滚动策略》

---

## 8. UC-07 查看等待/未执行状态

### 基本信息

- 参与者：操作者、前端页面、API
- 触发：打开 `waiting` 步骤或无 StepRecord 的节点
- 前置条件：Run 存在。

### 主流程

- `waiting`：显示“等待执行…”，offset=0，启动轮询；API 返回 200 空增量。
- 无 StepRecord：显示“未执行”，不启动轮询。
- `running` 但尚无输出：显示“执行中，等待输出…”。

### 异常流程

- 目录未创建：200 空增量，不误判为 404。
- 记录不存在但 Run 存在：404 `STEP_NOT_FOUND`，显示“未执行”。

### 后置条件

- 不把等待状态显示为失败或结束；
- 不因空轮询刷新 DOM。

### 关联

- `design.md`《4.6 错误语义》《7.2 启动条件》

---

## 9. UC-08 执行结束清理竞态

### 基本信息

- 参与者：执行引擎、API、文件系统、前端
- 触发：`finish_step` 与目录清理几乎同时发生
- 前置条件：前端正在轮询，步骤即将结束。

### 主流程

1. 引擎先 `finish_step` 写终态。
2. 引擎删除结果目录。
3. API 读取时若目录已删除，重新查询 StepRecord。
4. 新状态为终态：返回 404，前端回退数据库。
5. 新状态仍为 running：返回 200 空增量，下一轮继续。

### 异常流程

- `finish_step` 失败：结果目录保留，状态可能仍 running；由现有启动恢复/终止机制处理。
- 删除失败：数据库终态已可见，残留目录由启动清理。

### 后置条件

- 不出现“目录已删、数据库 running、前端无内容”的长时间空窗；
- 终态输出以数据库为准。

### 关联

- `design.md`《4.7 结束竞态处理》《5.3 异常路径》
