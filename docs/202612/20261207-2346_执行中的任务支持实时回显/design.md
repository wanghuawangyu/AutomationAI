# 执行中的任务支持实时回显 —— 技术设计

- 需求目录：`docs/202612/20261207-2346_执行中的任务支持实时回显/`
- 输入基线：`proposal.md`《执行中的任务支持实时回显 —— 需求文档》
- 关联页面：运行历史、OP 执行详情、Workflow 执行详情
- 设计日期：2026-12-08

---

## 1. 设计目标与约束

### 1.1 技术目标

1. 以现有 `.ai_auto_result-*` 临时结果目录为数据源，提供按字节 offset 的增量读取接口。
2. OP 执行详情在步骤运行期间以 1s 周期轮询，实时追加 stdout/stderr。
3. 步骤终态后由数据库接管，接口返回 404，前端停止轮询并刷新运行状态。
4. 通过“先写库、后删目录”消除结束阶段“目录已删、数据库仍 running”的竞态。
5. 改造包装脚本，使 shell/Python/PowerShell/prompt 四类执行路径的输出在执行期间持续落盘。
6. Workflow 执行详情通过节点下钻复用 OP 详情，不在画布节点上直接渲染输出。

### 1.2 设计约束

- 不新增数据库表、不新增字段、不做 schema 迁移。
- 不引入 WebSocket、SSE、PTY 或前端构建链，保持原生 HTML/JS。
- 实时输出只读取临时文件，不写入数据库；数据库仍是终态唯一事实来源。
- 接口路径固定为 `GET /api/runs/{run_id}/steps/{step_id}/output`。
- 单次每路读取上限 64 KiB；轮询间隔固定 1000ms，不读取 `general.poll_interval_ms`。
- stdout/stderr 合并展示，跨流严格时序不承诺还原。
- 所有输出按纯文本处理，前端禁止使用 `innerHTML` 渲染输出内容。
- 包装脚本不得把完整输出缓存在内存中再一次性写文件。

---

## 2. 总体架构

### 2.1 组件关系

```plantuml
@startuml
skinparam componentStyle rectangle

actor "操作者" as User
component "浏览器前端\nindex.html + api.js" as UI
component "API 层\napi/run.rs" as API
component "读取层\nlive_output" as Reader
component "执行器\nexecutor.rs" as Executor
component "引擎\nengine.rs" as Engine
database "SQLite\nstep_records" as DB
folder "运行目录\n<run_dir>/.ai_auto_result-*" as ResultDir
component "包装脚本\nrun.* / run.prompt.*" as Wrapper

User --> UI
UI --> API : GET /output
API --> DB : 定位 StepRecord
API --> Reader : 读取 stdout/stderr
Reader --> ResultDir : offset 增量读
UI --> API : GET /api/runs/{id}
API --> DB

Engine --> DB : insert/update StepRecord
Engine --> Executor : execute
Executor --> Wrapper : 启动
Wrapper --> ResultDir : 流式写入
Engine --> ResultDir : finish_step 后清理
@enduml
```

### 2.2 模块划分与职责

| 模块 | 位置 | 职责 | 依赖方向 |
|---|---|---|---|
| API handler | `src/api/run.rs` | 参数校验、StepRecord 定位、状态判定、错误映射、响应头 | 依赖 repo、live_output、executor |
| 实时读取 | 新增 `src/live_output.rs` | 路径打开、offset 读取、UTF-8 边界、64 KiB 截断、reset 判定 | 依赖 std/tokio，不依赖 API |
| 执行器 | `src/executor.rs` | 生成结果目录、暴露路径/清理函数、Python 环境变量 | 不依赖 API |
| 引擎 | `src/engine.rs` | 写终态后清理结果目录 | 依赖 executor |
| Client 测试 | `src/api/client.rs` | 临时执行结束后清理结果目录 | 依赖 executor |
| 前端 | `resource/ui/index.html`、`api.js` | 轮询状态机、增量渲染、滚动、404 回退、Workflow 画布刷新 | 依赖现有 API |
| 包装脚本 | `resource/scripts/*` | 用户脚本/CLI 输出流式落盘、协议隔离 | 由 executor 启动 |

依赖方向固定为：`api → live_output → 文件系统`；`engine → executor → 文件系统`；`ui → api`。读取层不反向依赖 API 或数据库，便于单元测试。

---

## 3. 数据与路径模型

### 3.1 StepRecord 身份

一次具体执行由四元组唯一确定：

```text
(run_id, step_id, activation_seq, retry_seq)
```

- `run_id`：`job_runs.run_id`。
- `step_id`：Workflow 节点 ID 或单次 OP 的 step ID。
- `activation_seq`：第几次激活，回跳时递增。
- `retry_seq`：同一次激活内的第几次重试。

`step_records` 已有字段足以定位，不需要新增 `record_id` 到接口参数中，也不使用 `record_id` 拼结果目录。

### 3.2 结果目录与文件路径（明确口径）

执行器当前生成 `execution_id` 的规则是：

```text
execution_id = {run_id}_{step_id}_{activation_seq}_{retry_seq}
```

实时接口必须使用同一规则：

```text
result_dir   = {run_dir}/.ai_auto_result-{execution_id}
stdout_path  = {result_dir}/stdout
stderr_path  = {result_dir}/stderr
rc_path      = {result_dir}/rc
outputs_path = {result_dir}/outputs.json
```

其中 `run_dir` 是执行器启动时通过 `executor::set_run_dir` 设置的全局运行目录；API 与执行器必须使用同一份 `run_dir`，不得由前端传入。

示例：

```text
run_id       = 3f2a...
step_id      = node_001
activation   = 2
retry        = 1

execution_id = 3f2a..._node_001_2_1
result_dir   = <run_dir>/.ai_auto_result-3f2a..._node_001_2_1
stdout       = <run_dir>/.ai_auto_result-3f2a..._node_001_2_1/stdout
stderr       = <run_dir>/.ai_auto_result-3f2a..._node_001_2_1/stderr
```

`client-test` 使用同一规则：

```text
<run_dir>/.ai_auto_result-client-test_test_1_1/stdout
<run_dir>/.ai_auto_result-client-test_test_1_1/stderr
```

### 3.3 路径生成 API

在 `executor.rs` 新增：

```rust
pub fn result_dir(ids: &ExecIds<'_>) -> Result<PathBuf, String>
pub fn cleanup_result_dir(ids: &ExecIds<'_>)
```

`result_dir` 内部只允许使用上述格式；`Result` 的 `Err` 携带路径安全校验失败原因，由 API 映射为 `400 VALIDATION_ERROR`。`cleanup_result_dir` 只删除该函数生成的目录，不接受任意路径参数。

`executor::execute` 不再在返回前删除 `.ai_auto_result-*`；只清理 `.main-*`、`.origin-*`、inner/protocol 等单次临时文件。结果目录统一由 `engine`、`client_test` 或启动清理负责。

### 3.4 路径安全

- `run_id`、`step_id` 必须来自已存在的 `step_records` 记录，不能直接使用 URL 原始字符串拼路径。
- 对 `run_id`、`step_id` 做路径组件校验：长度为 1..=128；拒绝 `/`、`\`、NUL、单独 `.`/`..`、盘符/UNC 前缀以及 Windows 非法字符 `*?"<>|:`；允许 Unicode、空格和普通点号（如 `a.b`）。
- `activation_seq`、`retry_seq` 必须是大于等于 1 的整数。
- `result_dir` 必须是 `run_dir` 的直接子目录，禁止 `..`、路径分隔符、盘符、UNC 路径。
- 不把 `stdout_path`、`stderr_path` 或任意文件路径暴露为请求参数。

### 3.5 数据模型与迁移

- 不新增表、不新增索引、不做数据迁移。
- `step_records` 现有 `activation_seq`、`retry_seq`、`status`、`raw_output`、`error`、`outputs` 足够支撑接口与终态回退。
- 查询主键路径为 `run_id + step_id`，现有 `idx_steps_run` 可先缩小范围；单次 Run 的 step 数有限，不新增索引。
- 旧 Run 的终态记录没有临时目录，接口按终态返回 404，前端读取数据库，不影响历史数据。

---

## 4. 接口设计

### 4.1 路由

```text
GET /api/runs/{run_id}/steps/{step_id}/output
```

注册位置：`src/api/mod.rs`，与现有 `/api/runs/:id/steps/:step` 并列。两个路由段数不同，不冲突。

### 4.2 查询参数

| 参数 | 必填 | 类型 | 规则 |
|---|---|---|---|
| `activationSeq` | 否 | 整数 | 与 `retrySeq` 同时提供；>= 1 |
| `retrySeq` | 否 | 整数 | 与 `activationSeq` 同时提供；>= 1 |
| `stdoutOffset` | 否 | 整数 | >= 0，默认 0，单位字节 |
| `stderrOffset` | 否 | 整数 | >= 0，默认 0，单位字节 |

校验顺序：

1. 解析 query；非数字、负数、半组三元组 -> `400 VALIDATION_ERROR`。
2. 校验 `run_id`、`step_id` 安全字符；不合法 -> `400 VALIDATION_ERROR`。
3. 查询 Run 是否存在；不存在 -> `404 RUN_NOT_FOUND`。
4. 查询 StepRecord；不存在 -> `404 STEP_NOT_FOUND`。
5. 判断 StepRecord 状态；终态 -> `404 OUTPUT_NOT_FOUND`。
6. 拼接结果目录并读取。

### 4.3 StepRecord 定位

在 `repo` 增加只读查询：

```rust
pub fn step_record_for_output(
    conn: &Connection,
    run_id: &str,
    step_id: &str,
    activation: Option<i64>,
    retry: Option<i64>,
) -> Option<Value>
```

查询规则：

- 三元组都缺省：

```sql
SELECT * FROM step_records
WHERE run_id=?1 AND step_id=?2
ORDER BY activation_seq DESC, retry_seq DESC
LIMIT 1
```

- 三元组都提供：

```sql
SELECT * FROM step_records
WHERE run_id=?1 AND step_id=?2
  AND activation_seq=?3 AND retry_seq=?4
LIMIT 1
```

返回给 API 的最小字段：`record_id`、`run_id`、`step_id`、`activation_seq`、`retry_seq`、`status`。API 不把 `record_id` 暴露给前端。

### 4.4 增量读取算法

新增 `src/live_output.rs`，核心类型：

```rust
pub struct StreamChunk {
    pub text: String,
    pub next_offset: u64,
    pub has_more: bool,
    pub reset: bool,
}

pub async fn read_stream(path: &Path, offset: u64, cap: usize) -> Result<StreamChunk, ReadError>
```

算法：

1. `cap` 固定为 `64 * 1024`。
2. 打开文件；文件不存在返回空 chunk（`text=""`、`next_offset=offset`、`has_more=false`、`reset=false`）。Windows 上读取句柄必须使用 `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`，允许与写入方、清理方并发，不能默认独占。
3. 读取文件长度 `len`。
4. 若 `offset > len`，视为文件被截断/重建：`reset=true`，从 0 读取。
5. `seek(offset)`，最多读取 `min(cap, len-offset)` 字节。
6. UTF-8 边界处理：
   - 优先用 `std::str::from_utf8` 判断完整字符；
   - 若末尾最多 3 字节是不完整 UTF-8 序列，回退到最后一个完整字符边界，未消费字节留给下一轮；
   - 若 offset 本身落在半个字符中，使用 `String::from_utf8_lossy` 生成替换字符，但 next_offset 必须前进到下一个字符边界，禁止原地死循环。
7. `next_offset = offset + 实际消费字节数`。
8. `has_more = next_offset < len`；若 `text` 为空且没有前进，返回 `has_more=false`，等待下一轮。
9. 权限、共享冲突、其他 IO 错误返回 `ReadError::Io`，由 API 映射为 `500 INTERNAL_ERROR`。

API 对两路分别调用 `read_stream`，但**reset 以两路为单位**，不需要额外 `stat`：

- 先按 `stdoutOffset`、`stderrOffset` 各读一次；
- 若任一返回 `reset=true`（说明该路 offset 已超过文件长度），两路都改用 offset=0 再读一次；
- 第二次读取的两段一起返回，`reset=true`，前端清空容器后同时追加，避免只重置一路导致另一路历史内容丢失；
- 若两路都没有 reset，直接使用第一次读取结果；
- 任一路 `has_more=true`，响应 `hasMore=true`，前端立即续读。

### 4.5 成功响应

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

- `stdoutOffset`/`stderrOffset` 是下一次请求应传入的字节游标。
- `status` 只可能是 `waiting` 或 `running`；终态不会返回 200。
- 响应头：`Cache-Control: no-store`。

### 4.6 错误语义

| 场景 | HTTP | 错误码 | 说明 |
|---|---|---|---|
| Run 不存在 | 404 | `RUN_NOT_FOUND` | 前端停止轮询 |
| StepRecord 不存在或三元组不匹配 | 404 | `STEP_NOT_FOUND` | 前端显示“未执行” |
| StepRecord 已终态 | 404 | `OUTPUT_NOT_FOUND` | 前端回退数据库 |
| 参数非法 | 400 | `VALIDATION_ERROR` | 前端停止当前轮询，并在输出区提示参数错误 |
| 文件读取 IO/权限错误 | 500 | `INTERNAL_ERROR` | 前端保留现有内容，下一轮重试 |

### 4.7 结束竞态处理

虽然 `engine` 已改为先写库后删目录，API 仍需处理“查询时 running、读取时目录已被删除”的窗口：

1. 查询 StepRecord，得到 `running`。
2. 结果目录不存在，或读取时返回 `NotFound`。
3. API 重新查询同一条 StepRecord。
4. 若新状态为终态，返回 `404 OUTPUT_NOT_FOUND`。
5. 若仍为 `waiting/running`，返回 `200` 空增量，前端下一轮继续。

该规则保证不会因为清理动作把一次正常轮询变成 500，也不会让前端在终态后继续空转。

---

## 5. 执行生命周期与清理

### 5.1 调整后的顺序

```plantuml
@startuml
participant "engine" as E
participant "executor" as X
participant "包装脚本" as W
database "SQLite" as DB
folder "结果目录" as D

E -> DB : insert StepRecord(waiting)
E -> DB : update status=running
E -> X : execute(ids)
X -> D : create .ai_auto_result-*
X -> W : spawn
W -> D : stdout/stderr 持续写入
W --> X : 进程退出
X --> E : ExecOutcome（结果目录保留）
E -> DB : finish_step 写终态/rawOutput/error
E -> D : cleanup_result_dir
@enduml
```

### 5.2 清理责任

| 调用方 | 清理时机 | 清理对象 |
|---|---|---|
| `engine::run_node_once` | `finish_step` 成功后 | 本次 `ExecIds` 对应的 `.ai_auto_result-*`；覆盖正常返回、重试前和 timeout 提前返回的所有路径 |
| `api::client::client_test` | 使用完 `ExecOutcome` 后 | `client-test_test_1_1` 结果目录 |
| `main.rs` 启动 | 进程启动时 | 所有残留 `.ai_auto_result-*` |
| `executor::execute` | 返回前 | 只清 `.main-*`、`.origin-*`、inner/protocol 等单次文件，不删结果目录 |

`engine` 必须在 `finish_step` 之后、任何 `return`/`continue` 之前完成清理；尤其 timeout 分支会提前返回，不能在正常路径末尾才清理。建议封装 `finish_and_cleanup`，避免遗漏。

### 5.3 异常路径

- `finish_step` 写库失败：保留结果目录，便于排查；Run/Step 可能停留 running，由现有启动恢复/终止机制处理。
- 清理删除失败：数据库终态已可见；接口按终态返回 404，残留目录由下次启动清理。
- 写库后、删除前进程崩溃：数据库终态已可见，前端正常回退；启动清理兜底。
- spawn 失败：`executor` 不再删除结果目录；`engine` 仍会写 failed 终态并清理，`client_test` 自行清理。

---

## 6. 包装脚本改造

### 6.1 通用要求

- 执行开始时以 truncate 方式创建/清空 `stdout_file`、`stderr_file`，禁止追加旧内容。
- 用户脚本/CLI 的 stdout、stderr 必须在执行期间持续写入对应文件，不得等进程退出再一次性写。
- 禁止 `ReadToEnd`/`ReadToEndAsync` 读取完整输出后 `WriteAllText`。
- 禁止 PowerShell 变量收集（如 `$so`）后 `Set-Content`。
- 单流内顺序保持不变；编码统一为 UTF-8 口径。Windows PowerShell 禁止用 `>` 直接写结果文件，因为 `Out-File` 默认编码可能是 UTF-16LE；必须显式按 UTF-8 字节/编码写入。
- 所有写结果文件的句柄必须以允许读共享的方式打开（Windows `FILE_SHARE_READ` / .NET `FileShare.Read`），否则 API 轮询会与写入方发生共享冲突。
- `OUTPUT_ARGS:` 只允许出现在包装脚本原始 stdout，不得进入 `stdout_file`。

### 6.2 `run.bash`

保持当前子 shell + 直接重定向：

```bash
source "$main_file" >"$stdout_file" 2>"$stderr_file"
```

包装层不增加缓存；子进程继承文件描述符。`OUTPUT_ARGS` 仍由 EXIT trap 写包装脚本 stdout。

### 6.3 `run.py`

1. 保存原始 stdout fd：`saved_stdout = os.dup(1)`。
2. 以 `os.open(..., O_WRONLY|O_CREAT|O_TRUNC)` 打开结果文件，`os.dup2` 到 fd 1/2。
3. `sys.stdout.reconfigure(line_buffering=True, write_through=True)`，确保 `print` 及时落盘。
4. `exec` 用户脚本；用户脚本及其 `subprocess` 子进程继承 fd 1/2，输出进入结果文件。
5. 执行结束后恢复 fd 1，协议 `OUTPUT_ARGS` 写到 `saved_stdout`。
6. 执行器设置 `PYTHONUNBUFFERED=1` 和 `PYTHONIOENCODING=utf-8`，降低 Python 层缓冲。
7. 结果文件写入失败必须写 `rc_file` 或 stderr，不能静默吞掉。

### 6.4 `run.ps1`

1. 保留现有 `INPUT_ARGS`/`OUTPUT_NAMES` 读取与 inner 子进程隔离。
2. inner 启动时先设置 UTF-8 输出编码：

```powershell
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Text.UTF8Encoding]::new($false)
```

3. 外层用 `System.Diagnostics.Process` 启动 inner（`UseShellExecute=false`、`RedirectStandardOutput/Error=true`），不要使用 `& $psExe ... > $stdout_file`：`>` 在 Windows PowerShell 5.1 走 `Out-File`，默认可能是 UTF-16LE，会破坏 UTF-8 口径。
4. 外层以 `FileMode.Create + FileAccess.Write + FileShare.Read` 打开两个结果文件，先同时启动两条异步读循环：从 `StandardOutput.BaseStream` / `StandardError.BaseStream` 读取一块，立即 `Write` + `Flush`（或等价的 `WriteAsync` + `FlushAsync`）到文件，再继续下一块；不得只调用一次 `CopyToAsync`（`FileStream` 默认缓冲会让小流量输出长时间不可见），也不得 `ReadToEnd` 或 `$so` 收集。
5. inner 不再把用户脚本输出收集到 `$so`；用户脚本的 success stream 直接进入 `stdout_file`，error stream 进入 `stderr_file`。
6. `OUTPUT_ARGS` 写入独立协议文件（如 `protocol-<executionId>.txt`），由外层读取后写到包装脚本原始 stdout；协议文件在退出时删除。
7. 外层将 inner 的退出码写入 `rc_file`；外层不把用户输出重新打印到 stdout。启动失败时写 stderr 与 `rc_file`，rc 使用 127。

### 6.5 `run.prompt.bash`

保持当前直接重定向：

```bash
"$W_AI_AUTO_OP_COMMAND" "$@" >"$stdout_file" 2>"$stderr_file"
```

包装层不增加缓存；stdin/参数模板逻辑不变。

### 6.6 `run.prompt.ps1`

1. 保留 `Split-Args`/`Quote-Arg` 与 inputMode 组装逻辑。
2. 使用 `System.Diagnostics.Process` 启动 CLI，`RedirectStandardOutput/Error=true`。
3. 不调用 `ReadToEndAsync` 后 `WriteAllText`；改为对 `StandardOutput.BaseStream`、`StandardError.BaseStream` 执行异步读循环：每读到一块就 `Write` + `Flush`（或等价的 `WriteAsync` + `FlushAsync`）到以 `FileMode.Create + FileAccess.Write + FileShare.Read` 打开的结果文件，再继续下一块。不要只调用一次 `CopyToAsync`，否则 `FileStream` 默认缓冲会让每秒一行的输出长时间不可见。
4. 两个 copy task 必须同时启动；stdin 写入完成并关闭后 `WaitForExit`，再等待两个 copy task 完成，避免只读一路导致另一路管道阻塞。
5. 按字节复制，不做二次转码；CLI 输出遵循 UTF-8 口径。启动失败写 stderr 和 `rc_file`。
6. `OUTPUT_ARGS` 不涉及此脚本；结果解析仍由 Executor 主线程完成后处理。

### 6.7 执行器环境

`executor::execute` 对 Python 执行增加：

```text
PYTHONUNBUFFERED=1
PYTHONIOENCODING=utf-8
```

现有 `PYTHONIOENCODING` 保留，新增 `PYTHONUNBUFFERED`；不影响 bash/PowerShell/prompt。

---

## 7. 前端设计

### 7.1 状态模型

OP 详情维护一个实时会话：

```text
live = {
  runId, stepId, activationSeq, retrySeq,
  stdoutOffset, stderrOffset,
  timer, controller, inFlight,
  lastStream: null | "stdout" | "stderr",
  active: boolean
}
```

约束：

- 同一时刻只有一个实时会话。
- 同一时刻最多一个在途请求；`inFlight=true` 时跳过本轮。
- 每次打开/切换记录都先 `stopLiveOutput()`，重置 offset、`lastStream`、DOM。
- 使用递归 `setTimeout`，不使用 `setInterval`，避免请求堆积。
- `AbortController` 取消离开页面/切换记录时的在途请求。

### 7.2 启动条件

| StepRecord 状态 | 行为 |
|---|---|
| `success` / `failed` / `timeout` / `cancelled` | 不轮询，直接渲染数据库 `rawOutput` + `error` |
| `waiting` | 清空容器，显示“等待执行…”，offset=0，启动轮询 |
| `running` | 清空容器，显示“执行中，等待输出…”，offset=0，启动轮询 |
| 无记录 | 显示“未执行”，不轮询 |

### 7.3 轮询流程

```plantuml
@startuml
participant "OP 详情" as UI
participant "API" as API
participant "DB" as DB

UI -> API : GET /output?stdoutOffset&stderrOffset
alt 200
  API --> UI : 增量 + next offsets
  UI -> UI : 追加 / 处理滚动
  alt hasMore
    UI -> API : 立即续读
  else 无更多
    UI -> UI : 1000ms 后再次请求
  end
else 404 OUTPUT_NOT_FOUND
  API --> UI : 404
  UI -> API : GET /api/runs/{run_id}
  API -> DB : 读 Run + steps
  API --> UI : 最新 Run
  UI -> UI : 停止轮询，刷新状态与输出
else 500
  API --> UI : 500
  UI -> UI : 保留内容，下一轮重试
end
@enduml
```

### 7.4 追加渲染

- 复用 `#opOutputBlock`，保留 `max-height:420px` 与 `overflow:auto`。
- stdout 使用普通文本节点；stderr 使用危险色 `span` 或等价文本节点。
- 所有内容使用 `textContent`/`createTextNode`，禁止 `innerHTML`。
- 从 stdout 切到 stderr 时，若末尾不是换行先补换行，再插入 `[stderr]` 标签；连续 stderr 不重复标签。
- 从 stderr 切到 stdout 时保证换行分隔。
- 终态全量输出顺序：`rawOutput` → `[stderr]` → `error`；两者都为空显示“无输出”。

### 7.5 滚动策略

更新前计算：

```text
atBottom = scrollHeight - scrollTop - clientHeight <= 8
```

| 场景 | 行为 |
|---|---|
| 增量更新且 atBottom=true | 更新后 `scrollTop = scrollHeight` |
| 增量更新且 atBottom=false | 保持当前 `scrollTop` |
| 终态全量更新且 atBottom=true | 替换后滚到底部 |
| 终态全量更新且 atBottom=false | 保持位置；新内容更短时限制到最大可滚动值 |
| reset 且 atBottom=true | 清空容器后追加，滚到底部 |
| reset 且 atBottom=false | 清空容器后追加，保持原 `scrollTop`；新内容更短时限制到最大可滚动值，不强制拉回 |
| 首次打开详情 | 视为 atBottom=true |
| 执行历史切换 | 视为首次打开：清空并重建输出状态，直接滚到新记录底部 |

用户从非底部重新滚回底部后，下一轮恢复自动跟随。

### 7.6 404 后状态刷新

收到 `404 OUTPUT_NOT_FOUND` 后：

1. 立即 `stopLiveOutput()`。
2. `mockFetch('/api/runs/' + runId)`；`mockFetch` 现有缓存逻辑会 upsert `RUNS`/`RUN_BY_ID`。
3. 从最新 Run 重新生成 `opHistoryData`，按当前三元组定位记录，更新状态徽标、耗时、开始/结束时间、历史下拉、入参/出参。
4. 输出容器替换为数据库 `rawOutput` + `error`。
5. 若 `currentOpFrom === 'from-wf'`，用最新 Run 重建 `currentWfNodes` 的 op 节点状态，调用 `renderExecCanvas()`；不切换视图。
6. 不重启输出轮询。

### 7.7 Workflow 节点下钻

- 画布节点点击仍调用 `openOpDetail(..., 'from-wf', nodeData, currentWfRunId)`。
- 只有 `noRecord=false` 的节点可进入；start/end 节点不进入。
- OP 详情返回按钮按 `currentOpFrom` 返回 `wfDetail`。
- 后台刷新只更新 `currentWfNodes` 与画布，不调用 `openWfDetail`（避免重新拉取并切换视图）。

### 7.8 生命周期清理

以下时点必须停止实时轮询并取消在途请求：

- `closeView()`
- `showView(name)` 且 `name !== 'opDetail'`
- `openOpDetail()` 打开另一个 OP
- `switchOpHistory()` 切换记录
- `beforeunload`

上述时点同时推进详情代次，使在途的终态刷新回调失效，不得在离开详情后回写 URL 或隐藏 DOM。

---

## 8. 可测试性与可观测性

- `live_output::read_stream` 为文件读取函数，可用临时文件直接构造 offset、UTF-8、截断用例。
- API handler 可在测试中构造临时 `run_dir` 与数据库记录，验证 200/400/404。
- 前端通过 Playwright 驱动真实页面；轮询间隔可在测试中保留 1000ms，用长任务等待。
- 关键失败记录：读取 IO 错误、目录/文件缺失、StepRecord 状态变化；沿用现有 `TraceLayer`，不新增指标系统。
- 不把输出内容写入日志，避免大输出和敏感信息进入日志。

---

## 9. 性能与容量

- 单次每路最多 64 KiB，最坏响应约 128 KiB；前端 `hasMore` 立即续读，避免 1s 周期拖慢大输出。
- 每次请求只读增量，不重读全文件；offset 由前端保存。
- 每 1s 一次请求，单机单详情页可接受；不做多标签页合并。
- 两路独立读取，顺序读取；单文件读取为异步 IO，不阻塞 API 线程。
- 大输出场景下，前端 DOM 持续增长；沿用现有 `pre-block` 限高与滚动，不在本次做虚拟滚动。
- 文件被截断时两路从 0 重读，最多重新读取 128 KiB/轮，避免一次性全量。

---

## 10. 安全与权限

- 接口只暴露 `run_id + step_id + activation/retry` 定位，不接受文件路径。
- 路径由数据库记录与固定格式生成，并做安全字符校验。
- 输出按纯文本渲染，禁止 HTML/脚本注入。
- 不新增认证机制，沿用当前单机应用的访问边界。
- 实时输出可能包含用户脚本的敏感内容；仅在现有 OP 详情页展示，不写入日志、不额外持久化。

---

## 11. 兼容性与迁移

- 新增路由，不改变现有 `/api/runs/:id/steps/:step` 的响应。
- 旧 Run 没有临时目录：终态直接 404，前端读数据库，行为与现状一致。
- 现有 OP 详情、Workflow 详情、运行历史、执行历史用例保持通过。
- 不修改 schema；部署时无需迁移。回滚需移除新路由与前端轮询，并恢复 `executor/engine/client/main` 的清理顺序及包装脚本资源；无数据回滚。
- 包装脚本改动随二进制内嵌资源发布；启动时按现有机制还原到 `.automation/scripts`。

---

## 12. 技术选型与决策记录

| 决策 | 选择 | 理由 | 被否决方案 |
|---|---|---|---|
| 实时通道 | HTTP 1s 轮询 | 无前端构建链、实现简单、与现有 `mockFetch` 一致 | WebSocket/SSE 需要新协议与生命周期管理 |
| 读取方式 | offset 增量读 | 大输出不重读、前端可控 | 每次整文件读取会造成重复与带宽浪费 |
| stdout/stderr | 单接口双字段 | 一次请求同步两路 offset，减少请求数 | 两个接口增加协调与竞态 |
| 记录定位 | `activationSeq/retrySeq` 可选三元组 | 兼容最新记录与历史切换 | 只传 step_id 无法区分重试 |
| 终态 | 404 + 数据库回退 | 终态唯一事实源明确 | 200 + 空内容会让前端误以为仍在运行 |
| 清理 | 先写库后删目录 | 消除结束竞态 | 执行器返回前删除会留下 running 窗口 |
| 前端定时 | 递归 setTimeout | 避免请求堆积 | setInterval 在慢请求下堆积 |
| 协议隔离 | 独立协议文件/原始 fd | 用户输出与 `OUTPUT_ARGS` 不混流 | 直接写 stdout_file 会污染 rawOutput |

---

## 13. 风险与待确认项

| 风险 | 影响 | 缓解 |
|---|---|---|
| prompt 类 `rawOutput` 是解析值 | 实时原始 stdout 与终态内容可能跳变 | 需求已接受；后续可增加原始 stdout 持久化字段 |
| stdout/stderr 分文件 | 跨流真实交错顺序不可还原 | 明确按轮询批次追加，单流内保持顺序 |
| 第三方 CLI 自身块缓冲 | 包装脚本无法保证逐行实时 | 记录风险；必要时后续引入 `stdbuf`/PTY |
| PowerShell 协议隔离 | 可能污染 stdout 或丢失 `OUTPUT_ARGS` | 独立协议文件 + 专项测试 |
| PowerShell 输出编码 | `>`/`Out-File` 可能写 UTF-16LE，实时读取乱码 | `ProcessStartInfo` + UTF-8 输出编码 + 中文用例 |
| Windows 文件共享冲突 | 写入中的文件无法被 API 并发读取 | 写入端 `FileShare.Read`；读取端 `FILE_SHARE_READ/WRITE/DELETE`；并发用例 |
| Python fd 重定向 | 子进程/恢复 fd 处理不当会丢输出 | `dup2` + 保存原始 fd + 子进程用例 |
| 大输出 DOM 增长 | 长时间任务页面变慢 | 本次不做虚拟滚动；64 KiB 分片与现有滚动容器控制 |
| `finish_step` 写库失败 | 目录保留、状态可能 running | 保留现场，依赖现有启动恢复/终止机制 |
| 多标签页重复轮询 | 单机资源浪费 | 单机场景接受，不做跨标签合并 |

无阻塞性待确认项。

---

## 14. 设计追溯

| 设计章节 | 承接需求 |
|---|---|
| 3.2 结果目录与文件路径 | `proposal.md`《4.1 实时输出接口》路径与安全 |
| 4.4 增量读取算法 | `proposal.md`《4.1.4 增量读取规则》 |
| 4.6 错误语义 | `proposal.md`《4.1.3 HTTP 状态语义》 |
| 5 执行生命周期与清理 | `proposal.md`《4.2 执行生命周期调整》 |
| 6 包装脚本改造 | `proposal.md`《4.2.4 包装脚本实时落盘》 |
| 7 前端设计 | `proposal.md`《4.3 OP 执行详情》《4.4 Workflow 执行详情》 |
| 12 技术选型 | `proposal.md`《1.1 已确认决策》 |
