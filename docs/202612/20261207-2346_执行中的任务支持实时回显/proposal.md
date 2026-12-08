# 执行中的任务支持实时回显 —— 需求文档

- 需求名称：执行中的任务支持实时回显
- 需求目录：`docs/202612/20261207-2346_执行中的任务支持实时回显/`
- 涉及页面：运行历史、OP 执行详情、Workflow 执行详情
- 编写日期：2026-12-07
- 关联设计：`docs/202610/20261014-2008_设计CLI工作流编排器/`（proposal-01 界面设计、proposal-02 后端设计、crud-05 运行历史）

---

## 1. 背景与目标

当前任务只有在执行成功、结果写入数据库之后，界面才能看到任务结果；执行过程中没有任何输出可见。

实际上，执行器已经把标准输出和标准错误重定向到临时结果目录中的 `stdout`、`stderr` 文件。这些文件在任务执行期间真实存在，只是没有接口暴露。

还需要注意：部分包装脚本目前存在“整段缓存”路径。`run.ps1` 用 `$so` 收集用户脚本输出后 `Set-Content`；`run.prompt.ps1` 用 `ReadToEndAsync` 等 CLI 结束后再 `WriteAllText`；`run.py` 使用 Python 层 `redirect_stdout` 且文件默认块缓冲。即使接口能读文件，执行中文件也可能一直没有内容。因此本次必须同步改造包装脚本，禁止整段缓存，让用户脚本/CLI 的输出边产生边落盘。

本次目标：

1. 新增实时输出查询接口，按 offset 游标增量读取 `stdout`、`stderr`。
2. OP 执行详情在任务运行中每秒轮询一次，持续显示输出。
3. 步骤结束后从数据库读取完整结果，并同步刷新运行状态。
4. 输出更新遵循“用户停留在底部才自动跟随”的滚动策略。
5. Workflow 执行详情通过点击画布节点进入 OP 详情后获得同样的实时回显能力。
6. 调整执行器清理顺序：先写数据库终态，再删除临时结果目录，消除结束时的竞态。
7. 改造 `run.xxx` 包装脚本：调用用户脚本/CLI 时不得整段缓存，stdout/stderr 必须在执行过程中持续写入结果文件。

### 1.1 已确认决策

| 决策点 | 结论 |
|---|---|
| stdout / stderr 展示 | 合并进同一个滚动容器，stderr 加 `[stderr]` 前缀和颜色区分 |
| 多次执行的定位 | 接口支持可选 `activationSeq`、`retrySeq`；缺省取最新，前端切换执行历史时传三元组 |
| 实时轮询间隔 | 固定 1000ms，独立于 `general.poll_interval_ms` |
| 终态输出口径 | 同时展示数据库 `rawOutput` 与 `error`（stderr），无论成功、失败还是超时 |
| 404 处理 | 收到 404 立即停止实时轮询，按数据库当前记录刷新状态与输出 |
| 临时目录清理顺序 | 先写数据库终态，再删除临时结果目录 |
| 包装脚本落盘 | 禁止整段缓存，stdout/stderr 必须在执行过程中持续写入结果文件 |

---

## 2. 范围

### 2.1 改动范围

| 层 | 文件 / 对象 | 改动 |
|---|---|---|
| 后端 | `src/api/mod.rs` | 注册 `GET /api/runs/:id/steps/:step/output` |
| 后端 | `src/api/run.rs` | 新增实时输出 handler：记录定位、参数校验、404 语义、增量读取 |
| 后端 | `src/executor.rs` | 暴露结果目录路径与清理函数；执行结束时不再自动删除结果目录 |
| 后端 | `src/engine.rs` | `execute` 返回后先 `finish_step` 写终态，再清理临时结果目录 |
| 后端 | `src/api/client.rs` | Client 测试执行在结果使用完毕后自行清理结果目录 |
| 后端 | `src/main.rs` | 保留启动时对残留 `.ai_auto_result-*` 的清理，作为崩溃/删除失败的兜底 |
| 包装脚本 | `resource/scripts/run.bash`、`run.py`、`run.ps1` | 用户脚本 stdout/stderr 流式写入文件，禁止整段缓存 |
| 包装脚本 | `resource/scripts/run.prompt.bash`、`run.prompt.ps1` | 外部 CLI stdout/stderr 边读边写文件，禁止 `ReadToEnd` 后一次性写 |
| 后端 | `src/executor.rs` | Python 执行环境增加 `PYTHONUNBUFFERED=1`，配合包装脚本消除 Python 层缓冲 |
| 前端 | `resource/ui/index.html` | OP 输出区实时追加、stderr 标识、滚动策略、轮询生命周期、404 后状态刷新 |
| 测试 | `src/tests/` | 增量读取、记录定位、UTF-8 边界、截断/offset 越界等单元测试 |
| 测试 | `tests/ui/` | 实时输出、滚动、终态回退、执行历史切换、Workflow 节点下钻等 UI 用例 |
| 文档 | `docs/202612/20261207-2346_执行中的任务支持实时回显/proposal.md` | 本文件 |
| 文档 | `docs/SUMMARY.md` | 追加需求索引 |

### 2.2 不改动范围

- 不新增数据库表或字段，不做 schema 迁移。
- 不改变 stdout/stderr 的内容、编码与结果文件格式，只调整包装脚本的落盘时机与缓冲策略。
- 不引入 WebSocket、SSE 或前端构建链。
- 默认不引入 PTY；第三方 CLI 自身的块缓冲问题在风险中说明。
- 不在 Workflow 画布节点上直接展示输出；仍通过点击节点进入 OP 详情查看。
- 不修改全局运行列表的 `general.poll_interval_ms`。
- 不把实时输出持久化；步骤结束后仍以数据库记录为唯一事实来源。
- 不支持已结束任务重新播放实时过程。

---

## 3. 现状与差距

| 现状 | 差距 |
|---|---|
| 执行器在 `.ai_auto_result-{run_id}_{step_id}_{activation}_{retry}/` 下写入 `stdout`、`stderr`、`rc`、`outputs.json` | 没有接口读取这些文件 |
| 执行器在返回前删除临时结果目录，`engine` 随后才写 `step_records` 终态 | 存在“文件已删、数据库仍 running”的结束竞态 |
| `run.ps1` 用 `$so` 收集输出后 `Set-Content`；`run.prompt.ps1` 用 `ReadToEndAsync` 后 `WriteAllText`；`run.py` 使用 Python 层重定向且默认缓冲 | 执行中文件可能为空或长时间不增长，实时回显看不到内容 |
| OP 执行详情已有 `#opOutputBlock`，限高 420px、可滚动 | 只在终态显示 `rawOutput` 或 `error`，没有实时增量 |
| `step_records` 已有 `activation_seq`、`retry_seq`、`status`、`raw_output`、`error` | 接口需要按三元组定位具体执行记录 |
| Workflow 画布节点点击已能进入 OP 执行详情 | 需要把当前 Run、节点 stepId 传入详情并启动轮询 |
| 全局自动刷新默认 2000ms | 实时输出需要独立的 1000ms 轮询节奏 |

---

## 4. 详细需求

### 4.1 实时输出接口

#### 4.1.1 路由与参数

```text
GET /api/runs/{run_id}/steps/{step_id}/output
```

查询参数：

| 参数 | 必填 | 类型 | 说明 |
|---|---|---|---|
| `activationSeq` | 否 | 整数 | 第几次激活；必须与 `retrySeq` 同时提供 |
| `retrySeq` | 否 | 整数 | 第几次重试；必须与 `activationSeq` 同时提供 |
| `stdoutOffset` | 否 | 非负整数 | stdout 已读取字节数，默认 0 |
| `stderrOffset` | 否 | 非负整数 | stderr 已读取字节数，默认 0 |

参数规则：

- 两个三元组参数同时缺省时，取该 `run_id + step_id` 下 `(activation_seq, retry_seq)` 最大的一条记录。
- 只传其中一个三元组参数，返回 `400 VALIDATION_ERROR`。
- offset 非数字或为负数，返回 `400 VALIDATION_ERROR`。
- `run_id` 或 `step_id` 不匹配数据库记录时，返回 `404`。

#### 4.1.2 成功响应

```json
{
  "stdout": "本轮新增 stdout 片段",
  "stderr": "本轮新增 stderr 片段",
  "stdoutOffset": 1024,
  "stderrOffset": 256,
  "hasMore": false,
  "reset": false,
  "status": "running"
}
```

| 字段 | 说明 |
|---|---|
| `stdout` | 本轮新增的 stdout 文本，无新增为空字符串 |
| `stderr` | 本轮新增的 stderr 文本，无新增为空字符串 |
| `stdoutOffset` | 下一次请求应传入的 stdout 字节游标 |
| `stderrOffset` | 下一次请求应传入的 stderr 字节游标 |
| `hasMore` | 是否因单次读取上限被截断；为 `true` 时前端立即续读 |
| `reset` | 是否因文件截断/游标越界而从头读取；前端收到后先清空容器再追加 |
| `status` | 当前 StepRecord 状态：`waiting` 或 `running` |

响应头：

```text
Cache-Control: no-store
```

#### 4.1.3 HTTP 状态语义

| 场景 | 状态码 | 错误码 | 前端行为 |
|---|---|---|---|
| Run 不存在 | 404 | `RUN_NOT_FOUND` | 停止轮询，显示错误/空态 |
| Run 存在但 Step 记录不存在 | 404 | `STEP_NOT_FOUND` | 停止轮询，显示“未执行” |
| StepRecord 已终态 | 404 | `OUTPUT_NOT_FOUND` | 停止轮询，回退数据库完整结果 |
| StepRecord 为 `waiting`/`running`，临时目录尚未创建 | 200 | - | 返回空增量，继续轮询 |
| StepRecord 为 `waiting`/`running`，目录存在 | 200 | - | 返回增量片段 |
| 参数非法 | 400 | `VALIDATION_ERROR` | 停止当前轮询并提示参数错误 |

关键约束：

- **404 只表示“步骤已终态或记录不存在”，不表示“结果目录刚被删除”**。
- 运行中目录尚未创建时返回 200 空增量，用于覆盖执行开始时的短暂窗口。
- 已终态时即使结果目录尚未物理删除，也返回 404；前端以数据库为准。

#### 4.1.4 增量读取规则

- offset 以字节为单位，不由前端解释内容长度。
- 单次每路最多读取 64 KiB；达到上限时返回 `hasMore: true`，前端立即续读，否则按 1000ms 节奏继续轮询。
- 只读取 `[offset, EOF)` 范围，不整文件重读。
- 按 UTF-8 完整字符边界截断，避免中文被切成半个字符；无法解码的字节使用替换字符。
- `offset` 超过当前文件长度时，视为文件被截断或重建：从 0 读取，返回 `reset: true`，前端清空输出容器后再追加。
- 单个文件不存在但结果目录存在时，该路按空增量处理，不返回 404。
- 读取失败（权限、IO 错误）返回 `500 INTERNAL_ERROR`；前端保留现有输出，下一轮继续重试。

#### 4.1.5 路径与安全

- 结果目录路径只能由 `run_id + step_id + activation_seq + retry_seq` 拼接得到。
- 不接受客户端传入文件路径、目录名或任意 offset 之外的定位参数。
- 读取前必须确认 Run 与 StepRecord 存在，禁止用未校验的路径拼接访问 `run_dir()` 之外的文件。
- 输出按纯文本处理，前端使用 `textContent`，禁止把输出内容当 HTML 解析。

---

### 4.2 执行生命周期调整

#### 4.2.1 当前顺序

```text
engine 插入 StepRecord(waiting/running)
  → executor 执行
  → executor 删除 .ai_auto_result-*
  → engine 调 finish_step 写终态
```

这会产生“目录已删、数据库仍 running”的窗口。

#### 4.2.2 调整后顺序

```text
engine 插入 StepRecord(waiting/running)
  → executor 执行并返回结果（保留 .ai_auto_result-*）
  → engine 调 finish_step 写终态与 rawOutput/error
  → engine 清理 .ai_auto_result-*
```

实现要点：

- `executor::execute` 仍然负责清理工作区内的 `.main-*`、`.origin-*` 临时文件。
- `executor::execute` 不再删除 `.ai_auto_result-*`。
- 新增结果目录路径计算函数与清理函数，接收 `ExecIds`，供 `engine` 与 Client 测试调用。
- `engine::run_node_once` 在 `finish_step` 成功后调用清理函数。
- `api/client.rs` 的 Client 测试没有数据库终态，使用完 `ExecOutcome` 后立即调用清理函数。
- `main.rs` 启动时继续清理残留 `.ai_auto_result-*`，覆盖“写库后、删除前进程崩溃”与删除失败。

#### 4.2.3 异常处理

- `finish_step` 写库失败：临时目录保留，便于排查；Run/Step 可能停留在 running，属于数据库写入异常，依赖现有错误处理与启动恢复，不在本次实时回显内解决。
- 清理删除失败：数据库终态已可见；接口按终态返回 404，残留目录由下次启动清理。
- 进程在写库后、删除前崩溃：数据库终态已可见，界面正常回退；残留目录由启动清理。

#### 4.2.4 包装脚本实时落盘（禁止整段缓存）

实时接口只能读取结果文件。如果 `run.xxx` 先把用户脚本输出缓存在内存里、等脚本结束再一次性写文件，那么执行期间文件为空，接口轮询再快也没有内容。因此包装脚本必须边执行边写。

强制要求：

1. **禁止整段缓存**：不得使用 `ReadToEnd` / `ReadToEndAsync` 读取完整输出后再 `WriteAllText`；不得把用户脚本输出收集到变量（如 PowerShell 的 `$so`）后 `Set-Content`；不得等进程退出后一次性落盘。
2. **边产生边写**：用户脚本/CLI 的 stdout、stderr 必须分别直接写入 `stdout_file`、`stderr_file`；每写入一块立即 flush，或使用进程级文件描述符重定向。执行开始时以 truncate 方式创建/清空结果文件，禁止追加到上一次执行的旧内容。
3. **Python 包装**：`run.py` 以行缓冲（`buffering=1`）打开结果文件；用户脚本及其子进程的 fd 1/2 必须指向结果文件，不能只重定向 Python 层的 `sys.stdout`。同时为 Python 执行环境设置 `PYTHONUNBUFFERED=1`。
4. **Python 出参协议隔离**：`run.py` 需要保留原始 stdout 的副本用于写 `OUTPUT_ARGS:` 协议行，不能因为 fd 1 重定向而把协议写进 `stdout_file`。
5. **PowerShell 包装**：`run.ps1` 不得再用 `. $main` 收集到 `$so` 后 `Set-Content`；改为进程级重定向或逐块读取并立即写入文件。`run.prompt.ps1` 不得等待 CLI 结束再写，必须并发读取 stdout/stderr 并持续落盘。`run.ps1` 的 `OUTPUT_ARGS:` 协议必须回到包装脚本原始 stdout，不得写入 `stdout_file`；若保留 inner 子进程，协议可用独立管道/临时文件回传后由外层输出。
6. **Bash 包装**：`run.bash`、`run.prompt.bash` 保持直接文件重定向；包装层不得增加任何输出缓存。对 Python 子进程同样依赖 `PYTHONUNBUFFERED=1`。
7. **prompt CLI**：stdin 交付 prompt 的逻辑不变；stdout/stderr 的读取与文件写入必须并行，避免只读一路导致另一路管道阻塞。
8. **编码与内容不变**：仍使用 UTF-8；stdout/stderr 内容、换行、顺序（单流内）与改造前一致，只改变落盘时机。
9. **失败可见**：结果文件打开失败、写入失败、CLI 启动失败必须写 `rc_file` 或 stderr，不能静默吞掉。
10. **验收口径**：以“脚本仍在运行时结果文件已经持续增长”为标准，不能只验证进程结束后文件内容正确。

说明：包装脚本只能保证自身不缓存。第三方 CLI 或 C 程序把 stdout 接到普通文件时可能使用块缓冲，这属于程序自身行为；本方案不默认引入 `stdbuf` / PTY，相关限制列入风险。

---

### 4.3 OP 执行详情

#### 4.3.1 输出容器

复用现有 `#opOutputBlock`：

- 仍位于“输出” section 内。
- 保留 `max-height: 420px` 与 `overflow: auto`。
- stdout 与 stderr 合并到同一个容器。
- stderr 首次出现或从 stdout 切换到 stderr 时插入 `[stderr]` 标签，并使用现有危险色。
- 连续 stderr 片段不重复插入标签。
- 空输出时显示“无输出”；运行中尚未收到首段输出时显示“执行中，等待输出…”。

#### 4.3.2 详情打开与状态判定

进入 OP 执行详情、切换执行历史时：

| 记录状态 | 行为 |
|---|---|
| `success` / `failed` / `timeout` / `cancelled` | 不启动轮询；直接渲染数据库 `rawOutput` + `error` |
| `running` / `waiting` | 清空输出容器，offset 置 0，启动 1000ms 轮询 |
| 无 StepRecord | 显示“未执行”，不轮询 |

每次打开或切换记录都必须：

1. 停止上一条记录的定时器。
2. abort 上一条记录的在途请求。
3. 重置 `stdoutOffset`、`stderrOffset`、`lastStream`。
4. 重置输出容器，禁止上一条记录内容残留。

#### 4.3.3 轮询流程

```text
startLiveOutput(record)
  → 立即请求一次
  → 200：追加增量 / 更新 offset / 处理滚动
  → hasMore=true：立即续读
  → hasMore=false：1000ms 后再请求
  → 404：停止定时器，刷新 Run 详情，渲染数据库结果
```

实现约束：

- 固定 1000ms，不读取 `general.poll_interval_ms`。
- 同一时刻只允许一个在途请求；上一轮未返回时跳过本轮，避免请求堆积。
- 使用 `AbortController` 取消离开页面/切换记录时的在途请求。
- 网络错误或 5xx：不清空现有输出，不改变 offset，下一轮继续重试。
- 200 且 `stdout`、`stderr` 均为空：不更新 DOM、不改变滚动位置。
- 200 且 `reset=true`：先清空容器，再按本轮片段重新追加。

#### 4.3.4 追加渲染

- stdout 以普通文本节点追加。
- stderr 使用带危险色的 `<span>` 或等价文本节点。
- 所有输出文本使用 `textContent` 或 `createTextNode`，禁止 `innerHTML`。
- 从 stdout 切换到 stderr 时，如果当前末尾不是换行，先补一个换行，再插入 `[stderr]` 标签。
- 从 stderr 切换到 stdout 时，同样保证两段之间有换行分隔。
- 终态全量渲染顺序：先 stdout，再 `[stderr]` 与 `error`；两者都为空时显示“无输出”。

#### 4.3.5 滚动策略

更新前先计算：

```text
atBottom = scrollHeight - scrollTop - clientHeight <= 8
```

| 场景 | 行为 |
|---|---|
| 增量更新且 `atBottom=true` | 更新后滚到 `scrollHeight` |
| 增量更新且 `atBottom=false` | 保持当前 `scrollTop`，不打断阅读 |
| 终态全量更新且 `atBottom=true` | 替换后滚到最底部 |
| 终态全量更新且 `atBottom=false` | 保持原位置；新内容更短时把 `scrollTop` 限制到新的最大可滚动值 |
| 执行历史切换 | 视为重新进入详情：重置容器、offset、折叠与滚动状态，直接滚到新记录底部 |
| 首次打开详情 | 视为 `atBottom=true`，直接看到最新输出 |

用户从非底部重新滚回底部后，下一轮增量更新恢复自动跟随。

#### 4.3.6 执行历史切换

- 下拉项仍按现有 `stepRecordsOf()` 生成，包含 `activationSeq`、`retrySeq`。
- 切换时调用 `replaceOpDetailQuery()` 同步 URL 三元组。
- 实时接口必须携带当前选项的 `activationSeq`、`retrySeq`，不能只传 run/step。
- 运行中记录从头开始实时显示；终态记录只读数据库。
- 切换后旧的轮询、offset、stderr 标签状态全部失效并重置。
- 切换记录会改变 URL 三元组，界面按“重新进入详情”重建：输出容器、折叠区、滚动位置均不继承旧记录，直接定位到新记录底部。

#### 4.3.7 404 后状态刷新

收到 `404 OUTPUT_NOT_FOUND` 后：

1. 立即停止定时器并 abort 在途请求。
2. 调用 `GET /api/runs/{run_id}` 拉取一次最新 Run。
3. 更新 `RUN_BY_ID` / `RUNS` 中对应记录。
4. 更新当前详情：状态徽标、耗时、结束时间、执行历史下拉、入参/出参。
5. 输出容器替换为数据库 `rawOutput` + `error`，按 4.3.5 的滚动规则处理。
6. 如果当前是从 Workflow 节点进入，刷新 Workflow 执行详情与画布节点颜色。
7. 按已确认的 B，不再对输出接口做额外补轮询。

由于执行器已改为“先写库、后删目录”，404 出现时数据库终态已经写入，正常情况下不会出现“404 后状态仍是 running”。

#### 4.3.8 生命周期清理

以下时点必须停止实时轮询并取消在途请求：

- `closeView()` 返回列表。
- `showView()` 切换到非 OP 详情视图。
- `openOpDetail()` 打开另一个 OP。
- `switchOpHistory()` 切换执行记录。
- 页面 `beforeunload`。

---

### 4.4 Workflow 执行详情

- Workflow 执行详情不在画布节点上直接展示输出。
- 点击运行中或有执行记录的节点，仍调用现有 `openOpDetail()`，传入当前 `runId`、节点 `workflowNodeId` 和 step 记录。
- 进入 OP 详情后，按 4.3 的规则启动实时轮询。
- 返回 Workflow 详情时恢复画布；如果步骤已结束，节点颜色与状态应已刷新。
- 无执行记录的节点继续沿用现有置灰/不可点逻辑。

---

### 4.5 终态输出口径

- 成功：`rawOutput` + 非空 `error`（stderr）都展示。
- 失败/超时：`rawOutput` + `error` 都展示，不再只显示 `error`。
- 两者都为空：显示“无输出”。
- `error` 与 `rawOutput` 完全相同时，仍按两段展示，不做内容去重。

注意：prompt 类 Client 的数据库 `rawOutput` 可能是按 `outputMode/jsonPath` 解析后的结果，不一定等于外部 CLI 原始 stdout。本方案不新增原始 stdout 持久化字段。

---

## 5. 约束

- 实时轮询固定 1000ms，不修改 `general.poll_interval_ms`。
- 接口路径以 `/output` 为准；原始描述中的 `/outut` 视为笔误。
- 404 是唯一实时结束信号；前端收到 404 后立即停止输出轮询。
- stdout/stderr 合并展示，跨流严格时序无法还原，按轮询批次追加。
- 不新增数据库字段，不修改包装脚本的入参协议与出参协议。
- 包装脚本必须流式落盘：禁止 `ReadToEnd` / `ReadToEndAsync` 后一次性写、禁止变量收集后 `Set-Content`、禁止等进程结束再写。
- Python 执行必须设置 `PYTHONUNBUFFERED=1`；`run.py` 的结果文件使用行缓冲，并让用户脚本子进程继承文件描述符。
- `OUTPUT_ARGS:` 协议仍写包装脚本原始 stdout，不得混入 `stdout_file`。
- 前端保持原生 HTML/JS，不引入构建步骤。
- 所有输出按纯文本处理，禁止 HTML 注入。
- 单次每路读取上限 64 KiB；`hasMore=true` 时立即续读。
- 滚动跟随阈值为 8px；用户主动上滚后不强制拉回。
- 不修改已经确认的需求范围之外的功能。

---

## 6. 验收标准

1. 启动持续输出 stdout / stderr 的长任务，执行中打开 OP 详情，1 秒内出现首批输出，后续内容持续追加。
2. stderr 内容带 `[stderr]` 标识和颜色，与 stdout 在同一滚动容器内。
3. 输出在底部时，新内容自动跟随到底部；用户上滚超过 8px 后，新内容不改变当前视口；重新滚到底部后恢复跟随。
4. 某一轮没有新数据时，输出 DOM 与滚动位置均不变化。
5. 单次读取达到 64 KiB 上限时返回 `hasMore=true`，前端续读后内容不重复、不丢段。
6. 步骤进入终态后，接口返回 404，前端停止轮询；状态徽标、耗时、结束时间同步更新。
7. 终态输出同时展示 `rawOutput` 与 `error`（stderr）；成功但有 stderr 时也不丢失 stderr。
8. 切换“第 N 次执行”时，接口按 `activationSeq/retrySeq` 返回对应记录；运行中切换重新从 offset 0 开始，终态切换直接读数据库。
9. Workflow 执行详情点击运行中的节点，进入 OP 详情后正常实时回显；结束后返回 Workflow 详情，节点状态已更新。
10. 运行中临时目录尚未创建时返回 200 空增量，不误触发 404，也不停止轮询。
11. 已终态但临时目录尚未物理删除时，接口仍返回 404，前端以数据库为准。
12. `run_id`、`step_id`、`activationSeq`、`retrySeq`、offset 非法时返回结构化 400/404；不存在路径穿越。
13. 执行器清理顺序为“`finish_step` 成功 → 删除临时目录”；删除失败或进程崩溃留下的目录由启动清理兜底。
14. 现有 OP 详情、Workflow 详情、运行历史、执行历史相关用例全部通过。
15. bash / python / powershell 用户脚本运行中，`stdout`、`stderr` 文件在进程退出前持续增长；不能出现“执行中文件为空，结束后一次性出现全部内容”。
16. `run.ps1` 不再使用 `$so` 整段收集后 `Set-Content`；`run.prompt.ps1` 不再使用 `ReadToEndAsync` 后 `WriteAllText`；prompt CLI 运行中即可看到增量。
17. `run.py` 用户脚本内部再启动子进程时，子进程 stdout/stderr 仍进入结果文件；`OUTPUT_ARGS:` 协议不污染 `stdout_file`。
18. 包装脚本改造不改变 stdout/stderr 编码、内容与单流顺序；现有执行器、prompt 解析相关用例通过。

---

## 7. 测试要点

### 7.1 后端单元测试

**重点用例：30s 实时读取。** 启动一次真实执行器任务，用户脚本每秒向 stdout 和 stderr 各打印一次递增计数，共运行 30s。测试进程不等待任务结束，而是每 500ms 调用一次增量读取逻辑，验证两路输出在任务执行过程中就能被读到，而不是结束后一次性出现。该用例耗时较长，标记为 `#[ignore]` 或独立 `long-test`，在实时回显验收时显式运行。

验收断言：

1. 任务启动后 3s 内，stdout 与 stderr 均至少读到 1 行完整计数。
2. 第 `i` 秒打印的计数，最迟在 `i + 2s` 内可读到；允许进程启动和调度抖动，但不能等到进程退出才出现。
3. 至少前 25 个计数在进程退出前已被读到，证明是实时读取而非终态回读。
4. 每次读取的 offset 单调递增，同一行不重复、不丢失，UTF-8 计数行完整。
5. 任务结束后，两路最终内容均包含 1–30 的全部计数；stdout 与 stderr 各自独立完整。
6. 记录每个计数的首次可见时间，测试失败时输出时间表，便于判断是包装脚本缓存还是读取接口问题。

| 用例 | 覆盖点 |
|---|---|
| **30s 实时读取（重点）** | 每秒向 stdout/stderr 写计数，执行中每 500ms 轮询；3s 内两路均有值，至少前 25 个计数在进程退出前可读，offset 不重复不丢失 |
| 首次读取 | offset=0 返回从头开始的片段 |
| 增量读取 | 第二次带上次 offset，只返回新增部分 |
| 无新增 | 返回空字符串，offset 不变 |
| 单次上限 | 超过 64 KiB 时 `hasMore=true`，下一次续读不重复 |
| UTF-8 边界 | 中文/emoji 不被切成半个字符 |
| 文件截断 | offset 超过文件长度时 `reset=true` 并从 0 读 |
| 记录定位 | 不传三元组取最新；传三元组精确匹配 |
| 状态语义 | waiting/running 空目录返回 200；终态返回 404 |
| 清理顺序 | `finish_step` 后目录仍存在，清理函数调用后消失 |

### 7.2 API 集成测试

- 运行中请求返回 200 增量，offset 递进正确。
- 终态请求返回 404 `OUTPUT_NOT_FOUND`。
- 不存在的 run/step 返回对应 404。
- 非法 offset / 半组三元组返回 400。
- 响应头 `Cache-Control: no-store`。

### 7.3 UI 测试

- 长任务实时追加 stdout/stderr。
- 底部跟随、上滚不打断、回到底部恢复。
- 无新数据不刷新 DOM。
- 终态 404 后回退数据库，状态徽标更新。
- 执行历史切换的实时/终态两条路径。
- Workflow 节点下钻与返回。
- 页面返回/切换详情后不再发请求。

### 7.4 包装脚本实时落盘测试

| 用例 | 覆盖点 |
|---|---|
| bash 长任务 | 循环每 200ms 输出 stdout/stderr，进程未退出时两文件均持续增长 |
| Python 长任务 | `print` 与 `sys.stderr.write` 在进程退出前落盘，文件不死锁 |
| Python 子进程 | 用户脚本 `subprocess` 启动的子进程输出进入结果文件，不落到包装脚本 stdout |
| PowerShell 长任务 | 不再等脚本结束才 `Set-Content`，执行中文件增长 |
| prompt CLI 长任务 | 假 CLI 每 300ms 输出并 sleep，`run.prompt.bash` / `run.prompt.ps1` 均能边读边写 |
| 协议隔离 | `OUTPUT_ARGS:` 只出现在包装脚本 stdout，不出现在 `stdout_file` |
| 内容回归 | 包装脚本改造前后，同一脚本的 stdout/stderr 内容与 UTF-8 编码一致 |

---

## 8. 风险与待确认项

- **Prompt 类终态语义**：实时阶段展示外部 CLI 原始 stdout，终态回退的 `rawOutput` 可能是解析后的值。若要求严格连续，需要新增原始 stdout 持久化字段，超出本次范围。
- **跨流时序**：stdout/stderr 分文件写入，合并后只能保证轮询批次顺序，不能保证真实交错顺序。
- **长任务无输出**：若进程异常但 StepRecord 仍为 running、目录一直不存在，前端会持续收到 200 空增量；依赖现有启动恢复/终止机制收敛，必要时后续增加最大等待时间。
- **大输出**：64 KiB/流/次的截断需要 `hasMore` 与续读用例覆盖，否则可能表现为输出延迟。
- **包装脚本改造风险**：PowerShell 进程重定向/协议隔离、Python fd 1/2 重定向与原始 stdout 协议回传、并发读写 stdout/stderr 都可能引入死锁或协议污染，需要逐类型做长任务与子进程用例。
- **第三方 CLI 自身缓冲**：包装脚本只能保证自身不缓存；C/C++、部分 CLI 在 stdout 指向普通文件时可能块缓冲，仍可能出现延迟。若要求任意第三方程序逐行实时，需要额外评估 `stdbuf` 或 PTY 方案，本方案不默认引入。
- **多标签页**：每个打开的详情页各自 1 秒轮询，单机场景可接受，不做跨标签页合并。
- **数据库写入失败**：`finish_step` 失败时临时目录会保留，状态可能仍为 running；属于现有数据库异常处理范围。
- **待确认项**：无阻塞性待确认项。若需要调整 64 KiB 上限、8px 滚动阈值或 prompt 原始 stdout 持久化，请在实现前提出。

---

## 9. 实施顺序

1. 改造 `run.xxx` 包装脚本：禁止整段缓存，stdout/stderr 流式落盘，Python 子进程继承结果文件描述符，`OUTPUT_ARGS` 协议隔离。
2. 调整执行器生命周期：保留结果目录，新增路径/清理函数，`engine` 先写库后清理。
3. 实现增量读取纯函数与单元测试。
4. 注册实时输出接口，补齐 200/400/404 语义。
5. 前端实现轮询状态机、合并渲染、滚动策略、历史切换与 404 回退。
6. 接入 Workflow 节点下钻与状态刷新。
7. 补包装脚本实时性、API 集成、Playwright UI 用例与回归。
