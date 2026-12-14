# Workflow 重试锚点语义 —— 技术设计

## 1. 设计目标与约束

### 1.1 技术目标

- 将重试起点从“最后一条 failed/timeout step”改为“导致 Workflow 无法继续的锚点集合”。
- 锚点覆盖 `failed`、`timeout`、`cancelled`、`success` 四种状态，支持单锚点与多锚点。
- 锚点在 Run 进入终态时计算并持久化，重试时由服务端重新校验。
- 重试新建 Run，复制可复用的 `success` 记录，排除锚点及其下游。
- 运行历史、执行详情、重试弹窗统一使用锚点信息，不再依赖单个 `failedStep`。
- Workflow 新执行不再产生 `timeout` 终态，节点超时按失败出边规则参与判断。

### 1.2 技术约束

- 不新增 Run / step 状态枚举；沿用 `waiting`、`running`、`terminating`、`success`、`failed`、`cancelled`、`timeout`。
- 不改变普通取消“停止派发、运行中 OP 自然结束”的语义。
- 不改变强制终止“kill 进程树、立即落 cancelled”的语义。
- 重试始终新建 Run，不重新打开原 Run。
- 锚点由服务端计算，客户端不传锚点、不自行拼装锚点。
- 保持单机 daemon、单实例 SQLite 的运行模型。
- 不引入前端构建链，只修改 `resource/ui/` 下的静态 HTML / JS / CSS。
- 文件编码：`.md` / `.rs` / `.py` 使用 UTF-8 无 BOM + LF；不修改既有换行风格。

## 2. 总体架构

### 2.1 系统边界

本次改动全部位于现有单机 daemon 内：

- HTTP API 层负责列表、详情、`can-retry`、`retry`、普通取消、强制终止。
- Engine 层负责 Workflow 调度、终态写入、取消前沿快照。
- Repository 层负责 Run、StepRecord、锚点、取消标记的持久化。
- 静态 UI 通过现有 `/api/runs`、`/api/runs/{id}`、`/api/runs/{id}/can-retry`、`/api/runs/{id}/retry` 获取数据。

不新增外部服务、消息队列、WebSocket / SSE。

### 2.2 上下文关系

```plantuml
@startuml
actor User
participant "Web UI" as UI
participant "API /api/runs" as API
participant "Retry Logic\nsrc/retry.rs" as RETRY
participant "Engine\nsrc/engine.rs" as ENG
participant "Repository\nsrc/repo/run.rs" as REPO
database "SQLite" as DB

User -> UI: 打开运行历史 / 执行详情
UI -> API: GET /api/runs 或 /api/runs/{id}
API -> REPO: 读取 Run / Step / 锚点
API -> RETRY: can_retry(run, wf, job, anchors)
RETRY --> API: canRetry + reason
API --> UI: retryAnchors / retryStepIds / canRetry

User -> UI: 点击重试
UI -> API: POST /api/runs/{id}/retry
API -> RETRY: 重新计算并校验锚点
API -> REPO: 新建 Run + 写 retry_from_step_ids
API -> REPO: 复制可复用 success 记录
API -> ENG: spawn_run(newRunId)
ENG -> RETRY: 解析锚点 / 计算重试范围
ENG -> DB: 按锚点恢复调度
@enduml
```

### 2.3 关键设计原则

1. **状态与锚点分离**：`step.status` 表达节点自身执行结果；`run_retry_anchors` 表达该节点是否导致 Workflow 无法继续。成功死路节点的 `status=success`，同时可以是锚点。
2. **只标记直接边界**：锚点不递归包含下游；下游通过 `retry_scope` 计算，不写入锚点表。
3. **服务端权威**：客户端只展示 `retryAnchors`，`POST /retry` 不接收锚点列表。
4. **终态一次写入**：锚点在 Run 进入 `failed` / `cancelled` 时与 Run 终态在同一事务写入，避免列表/详情看到半成品。
5. **重试范围隔离**：新 Run 只允许锚点及其下游派发，避免复制成功记录后误跑无关分支。

## 3. 模块划分与职责

| 模块 | 职责 | 依赖 |
| --- | --- | --- |
| `src/retry.rs`（新增） | 锚点计算、去重排序、下游 BFS、重试范围、可重试资格、`retry_from_step_ids` 归一化；`src/main.rs` 增加 `mod retry;` | `repo` |
| `src/repo/run.rs` | `RetryAnchor` 模型、锚点表 CRUD、批量查询、`cancel_mode`、`cancel_requested`、`retry_from_step_ids`、终态事务 | SQLite |
| `src/engine.rs` | `LiveRun` 活跃节点/前沿快照、终态写锚点、Workflow 节点超时语义、`drive_wf` 多锚点恢复 | `repo`、`retry` |
| `src/api/run.rs` | 列表/详情附加锚点与 canRetry、`run_can_retry`、`run_retry`、普通取消/强制终止锚点写入 | `repo`、`retry`、`engine` |
| `src/daemon.rs` | 启动迁移：新增列、锚点表由 schema 创建、孤儿锚点清理 | `repo` |
| `src/repo/retention.rs` | 超期 / 单 Job 超量 / 总量超量清理 Run 时同步清理锚点 | SQLite |
| `resource/schema.sql` | `run_retry_anchors` 表、`job_runs` / `step_records` 新列 | - |
| `resource/ui/index.html` | 列表列、重试弹窗、执行详情状态、画布锚点标记 | `api.js`、`workflow-canvas.js` |
| `resource/ui/api.js` | 锚点读取、`canRetryOf`、`failedStepOf`、`canRetryInfo` 兼容 | - |
| `resource/ui/workflow-canvas.css` | `st-cancel`、`retry-anchor` 样式 | - |
| `resource/ui/workflow-canvas.js` | 运行态节点增加/移除 `retry-anchor` class | - |

依赖方向：`api` / `engine` → `retry` → `repo`；`repo` 不依赖 `retry` 的业务判断，只接收 `RetryAnchor` 数据。

## 4. 关键流程与时序

### 4.1 终态写入锚点

```plantuml
@startuml
participant "drive_wf" as WF
participant "engine_finalize" as FIN
participant "retry" as RETRY
participant "repo::finalize_run" as REPO
database SQLite

WF -> FIN: status=failed/success/cancelled
FIN -> FIN: 读取 run / wf / 最新 steps
FIN -> RETRY: anchors_for_terminal(conn, run_id, status, frontier)
RETRY -> RETRY: 逐节点计算可激活出边
RETRY -> RETRY: 生成/去重/排序锚点
RETRY --> FIN: Vec<RetryAnchor>
FIN -> REPO: finalize_run(..., cancel_mode, anchors)
REPO -> SQLite: BEGIN IMMEDIATE
REPO -> SQLite: UPDATE job_runs 终态
REPO -> SQLite: DELETE/INSERT run_retry_anchors
REPO -> SQLite: waiting step -> cancelled
REPO -> SQLite: COMMIT
FIN -> FIN: record_engine_event(含锚点数量)
@enduml
```

- `engine_finalize` 是 Engine 终态唯一入口；所有 Workflow 终态都经它写锚点。
- `success` 终态写空锚点，清空旧表记录（正常新 Run 不存在旧记录）。
- `failed` / `cancelled` 终态写计算出的锚点。
- `finalize_run` 由单条 UPDATE 改为事务，保证 Run 状态与锚点一致。

### 4.2 普通取消

```plantuml
@startuml
actor User
participant "API run_terminate" as API
participant "LiveRun" as LIVE
participant "drive_wf" as WF
participant "engine_finalize" as FIN
participant "repo" as REPO

User -> API: POST /terminate
API -> LIVE: 读取 active_nodes + frontier_nodes
API -> LIVE: cancel_frontier = 快照
API -> REPO: cancel_mode='graceful'
API -> REPO: running step 标记 cancel_requested=1
API -> REPO: waiting step -> cancelled
API -> LIVE: cancel=true (reason=user)
API -> REPO: status=terminating
WF -> WF: 停止派发，等待运行中节点完成
WF -> FIN: status=cancelled
FIN -> REPO: 读取 cancel_requested steps + frontier
FIN -> REPO: 计算直接后继合成锚点
FIN -> REPO: finalize_run(anchors)
@enduml
```

- `active_nodes`：`drive_wf` 派发节点前加入，join 后移除。
- `frontier_nodes`：每轮 `ready` 计算后、派发前覆盖写入；用于取消瞬间尚未派发的就绪节点。
- `run_terminate` 在 `app.cancel` 之前完成快照和数据库标记，避免 Engine 先收敛导致漏算。
- 运行中节点完成后，`engine_finalize` 读取 `cancel_requested` 的最新 step 状态：
  - 成功：直接后继中无 step 记录的操作节点 -> `cancelled_successor` 合成锚点。
  - 失败/超时：有失败出边 -> 直接后继合成锚点；无失败出边 -> 自身锚点。
  - 已取消：自身 `cancelled_running` 锚点。
- `frontier_nodes` 中无记录的节点 -> `cancelled_successor` 合成锚点。
- 合成锚点的后继不标记。

### 4.3 强制终止

```plantuml
@startuml
participant "API force_terminate" as API
participant "process::kill_tree" as KILL
participant "retry" as RETRY
participant "repo::cancel_run_immediately" as REPO

API -> API: 读取 running steps
API -> KILL: 逐个 kill 进程树
KILL --> API: killed / failed
alt 有 kill 失败
  API -> REPO: 已 kill 的 step -> cancelled
  API -> REPO: status=terminating
else 全部成功
  API -> RETRY: anchors_for_force(run_id, running_step_ids)
  RETRY --> API: running cancelled 锚点 + 既有 failed/timeout 锚点
  API -> REPO: cancel_run_immediately(cancel_mode='force', anchors)
end
@enduml
```

- 强制终止只把“运行中且被 kill”的节点作为 `cancelled_running` 锚点。
- 既有 failed/timeout 锚点继续保留，合并去重。
- 被终止节点的后继不加入锚点。
- 有 kill 失败时不写终态锚点，Run 进入 `terminating`，等待后续收敛。

### 4.4 多锚点重试

```plantuml
@startuml
participant "API run_retry" as API
participant "retry" as RETRY
participant "repo" as REPO
participant "engine drive_wf" as WF

API -> REPO: run_by_id + 锚点
API -> RETRY: can_retry(run, wf, job, anchors)
RETRY --> API: true / reason
API -> REPO: create_run_for_job / create_virtual_run
API -> RETRY: downstream_scope(anchors)
RETRY --> API: retry_scope
API -> REPO: UPDATE 新 Run retry_from_step_ids
API -> REPO: copy_success_steps(排除 retry_scope)
API -> WF: spawn_run(new_run_id)
WF -> WF: 解析 retry_from_step_ids
WF -> WF: 激活锚点所有入边
WF -> WF: 从复制 success 重建出边状态
WF -> WF: 只派发 retry_scope 内节点
@enduml
```

- `retry_scope` = 锚点集合 + 从锚点出发沿所有出边 BFS 到的操作节点集合。
- 复制 success 时排除整个 `retry_scope`，因此锚点及其下游不会带旧记录。
- 锚点自身即使旧状态是 `success`，也会因被排除而重新执行。
- 非锚点的成功前驱可以复制；`drive_wf` 用复制记录的出边重建 `st`，保证汇合节点能拿到其他分支的已完成边。

## 5. 接口与数据契约

### 5.1 内部数据结构

`src/repo/run.rs` 定义并 re-export：

```rust
#[derive(Clone, Debug, Default)]
pub struct RetryAnchor {
    pub step_id: String,
    pub op_id: String,
    pub op_version: i64,
    pub op_name: String,
    pub status: String,
    pub reason: String,
    pub synthetic: bool,
    pub activation_seq: Option<i64>,
    pub retry_seq: Option<i64>,
    pub sort_order: i64,
}
```

说明：`run_retry_anchors` 表本身有 `run_id`，并与 `step_id` 组成主键；`RetryAnchor` 是“单个 Run 内”的领域对象，不带 `run_id`，由 `replace_retry_anchors(conn, run_id, ...)` / `retry_anchors(conn, run_id)` 的入参限定。批量查询 `retry_anchors_by_run_ids` 以 `run_id` 分组返回，避免结构体与入参重复且不一致。

`src/retry.rs` 对外函数：

```rust
pub fn anchors_for_terminal(
    conn: &Connection,
    run_id: &str,
    status: &str,
    cancel_frontier: &[String],
) -> Result<Vec<RetryAnchor>, String>;

pub fn anchors_for_force(
    conn: &Connection,
    run_id: &str,
    running_step_ids: &[String],
) -> Result<Vec<RetryAnchor>, String>;

pub fn downstream_scope(
    conn: &Connection,
    run_id: &str,
    anchors: &[RetryAnchor],
) -> Result<HashSet<String>, String>;

pub fn can_retry(
    run: &Value,
    wf: Option<&Value>,
    job: Option<&Value>,
    anchors: &[Value],
) -> (bool, Option<String>);

pub fn retry_step_ids(anchors: &[RetryAnchor]) -> Vec<String>;

pub fn parse_retry_step_ids(run: &Value) -> Vec<String>;
```

- `can_retry` 直接消费 API 层已加载的锚点 JSON（列表/详情/can-retry 共用），避免重复反序列化；纯锚点算法仍使用 `RetryAnchor`。
- `anchors_for_terminal` 内部加载 Run、Workflow、最新 StepRecord；调用方只传取消前沿。
- `anchors_for_force` 内部加载 Run、Workflow、最新 StepRecord。
- `parse_retry_step_ids` 优先读 `retryFromStepIds` 数组；为空时回退旧 `retryFromStepId`。

### 5.2 Repository 接口

```rust
pub fn retry_anchors(conn: &Connection, run_id: &str) -> Vec<Value>;
pub fn retry_anchors_by_run_ids(
    conn: &Connection,
    run_ids: &[String],
) -> Result<HashMap<String, Vec<Value>>, String>;
pub fn replace_retry_anchors(
    conn: &Connection,
    run_id: &str,
    anchors: &[RetryAnchor],
) -> Result<(), String>;
pub fn mark_cancel_requested(conn: &Connection, run_id: &str) -> Result<usize, String>;
```

`finalize_run` 与 `cancel_run_immediately` 扩展参数：

```rust
pub fn finalize_run(
    conn: &Connection,
    run_id: &str,
    status: &str,
    terminated_by: Option<&str>,
    timeout_step: Option<&str>,
    timeout_op: Option<&str>,
    cancel_mode: Option<&str>,
    anchors: &[RetryAnchor],
) -> Result<usize, String>;

pub fn cancel_run_immediately(
    conn: &Connection,
    run_id: &str,
    running_error: &str,
    outputs: &HashMap<String, CancelOutput>,
    cancel_mode: &str,
    anchors: &[RetryAnchor],
) -> Result<bool, String>;
```

- `finalize_run` 使用 `TransactionBehavior::Immediate`：更新 Run、取消 waiting step、替换锚点，一次提交。
- `cancel_run_immediately` 在现有事务内增加 `cancel_mode` 和锚点替换。
- `mark_cancel_requested` 只标记 `status='running'` 的 step，不清除已完成状态。

### 5.3 HTTP API

#### GET `/api/runs`

在现有分页项上增加：

```json
{
  "retryAnchors": [
    {
      "stepId": "step_b",
      "opId": "op_1",
      "opVersion": 3,
      "opName": "通知",
      "status": "failed",
      "reason": "failed_no_outgoing",
      "synthetic": false,
      "activationSeq": 1,
      "retrySeq": 1
    }
  ],
  "retryStepIds": ["step_b"],
  "canRetry": true,
  "canRetryReason": null
}
```

- `failedStep` 保留，值取第一个 `failed` / `timeout` 锚点；没有则为 `null`，仅用于旧客户端兼容。
- 列表用一次 `retry_anchors_by_run_ids` 批量查询，不逐 Run 查询。

#### GET `/api/runs/{runId}`

在完整 Run 上增加：

- `retryAnchors`、`retryStepIds`、`canRetry`、`canRetryReason`；
- 每个 step 增加 `isRetryAnchor`、`retryAnchorReason`（锚点表中有该 stepId 时为 true）。

#### GET `/api/runs/{runId}/can-retry`

```json
{
  "canRetry": false,
  "reason": "没有可重试的阻塞节点。",
  "retryStepIds": [],
  "retryAnchors": []
}
```

#### POST `/api/runs/{runId}/retry`

- 成功：`200 { "runId": "..." }`。
- 不可重试：`409 RETRY_NOT_ALLOWED`，message 使用 `can_retry` 的 reason。
- 队列满：`409 CONCURRENCY_CONFLICT`。
- 创建失败：`500 INTERNAL_ERROR`。
- 不接受请求体锚点；忽略客户端传入值。

### 5.4 错误语义

| 场景 | HTTP | code | 说明 |
| --- | --- | --- | --- |
| Run 不存在 | 404 | `RUN_NOT_FOUND` | 保持现状 |
| 非 Workflow | 409 | `RETRY_NOT_ALLOWED` | “仅 Workflow 支持重试。” |
| 非终态 | 409 | `RETRY_NOT_ALLOWED` | “Run 未结束，无法重试。” |
| success | 409 | `RETRY_NOT_ALLOWED` | “执行成功的 Workflow 不可重试。” |
| timeout 存量 | 409 | `RETRY_NOT_ALLOWED` | “超时 Run 不支持重试，请使用重跑。” |
| 锚点为空 | 409 | `RETRY_NOT_ALLOWED` | “没有可重试的阻塞节点。” |
| 版本不一致 / needsUpdate | 409 | `RETRY_NOT_ALLOWED` | 保持现有文案 |
| 队列满 | 409 | `CONCURRENCY_CONFLICT` | 保持现状 |

## 6. 数据模型与存储

### 6.1 `run_retry_anchors`

```sql
CREATE TABLE IF NOT EXISTS run_retry_anchors (
    run_id          TEXT NOT NULL,
    step_id         TEXT NOT NULL,
    op_id           TEXT NOT NULL,
    op_version      INTEGER NOT NULL DEFAULT 1,
    op_name         TEXT NOT NULL,
    status          TEXT NOT NULL
                    CHECK (status IN ('success','failed','timeout','cancelled')),
    reason          TEXT NOT NULL
                    CHECK (reason IN (
                        'failed_no_outgoing',
                        'timeout_no_outgoing',
                        'cancelled_running',
                        'cancelled_successor',
                        'success_no_outgoing'
                    )),
    synthetic       INTEGER NOT NULL DEFAULT 0,
    activation_seq  INTEGER,
    retry_seq       INTEGER,
    sort_order      INTEGER NOT NULL DEFAULT 0,
    created_at_ms   TEXT NOT NULL,
    PRIMARY KEY (run_id, step_id),
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_retry_anchors_run
    ON run_retry_anchors(run_id, sort_order);
```

- 主键 `(run_id, step_id)` 保证同一节点只保留一个锚点。
- `synthetic=1` 的锚点没有 step 记录，`activation_seq` 取取消时最后一条已完成 step 的 `seq`，`retry_seq` 为 `NULL`。
- `sort_order` 按 Workflow 节点顺序生成，未知节点排在最后。

### 6.2 `job_runs` 新列

```sql
ALTER TABLE job_runs ADD COLUMN cancel_mode TEXT
    CHECK (cancel_mode IN ('graceful','force'));
ALTER TABLE job_runs ADD COLUMN retry_from_step_ids TEXT NOT NULL DEFAULT '[]';
```

- `cancel_mode` 可空：普通失败 Run 为空；普通取消为 `graceful`；强制终止为 `force`。
- `retry_from_step_ids` 存 JSON 数组；旧 `retry_from_step_id` 继续写第一个锚点。
- 新 Run 的 `retry_from_step_ids` 由服务端计算后写入。

### 6.3 `step_records` 新列

```sql
ALTER TABLE step_records ADD COLUMN cancel_requested INTEGER NOT NULL DEFAULT 0;
```

- 普通取消请求时，将当时 `status='running'` 的记录置 1。
- 运行中节点后续完成 `success` / `failed` / `timeout` 时保留该标记，供 `engine_finalize` 计算直接后继。
- 强制终止在 `cancel_run_immediately` 中同样置 1，便于事件排查；锚点判断以 `status='cancelled'` 为准。

### 6.4 迁移方式

- `resource/schema.sql` 增加 `CREATE TABLE IF NOT EXISTS` 和新列定义，新建库直接生效。
- `src/daemon.rs` 启动时对存量库执行：
  - `ensure_column("job_runs", "cancel_mode", "TEXT")`
  - `ensure_column("job_runs", "retry_from_step_ids", "TEXT NOT NULL DEFAULT '[]'")`
  - `ensure_column("step_records", "cancel_requested", "INTEGER NOT NULL DEFAULT 0")`
- 不重建表、不迁移历史状态、不自动回填旧 Run 锚点。
- 存量 `timeout` Run 保持原状态，`canRetry=false`。

### 6.5 JSON 读取兼容

`run_json` / `run_summary_json`：

- 读取 `retry_from_step_ids`；解析失败或为空时，回退 `retry_from_step_id` 组成单元素数组。
- 始终返回 `retryFromStepIds` 数组，同时保留 `retryFromStepId`。
- `run_json` 在 `with_steps=true` 时加载锚点，并给命中的 step 写入 `isRetryAnchor` / `retryAnchorReason`。

### 6.6 保留策略与锚点清理

现有 `cleanup_history` 按三条策略删除终态 Run：

1. 单条保存时长；
2. 单 Job 保留条数；
3. 整体保留条数。

锚点表以 `run_id` 外键 `ON DELETE CASCADE` 关联 `job_runs`，删除 Run 时数据库会级联删除锚点。除此之外再加一层显式清理，避免历史库、外键未开启或异常中断留下孤儿：

- `repo::retention::delete_runs` 在 `DELETE FROM job_runs` 返回 `Ok` 后执行：
  ```sql
  DELETE FROM run_retry_anchors WHERE run_id = ?1
  ```
  先删 Run、再删锚点：级联已删除时该语句为 0 行；若级联未生效，则补删孤儿。`DELETE FROM job_runs` 返回 `Err` 时跳过兜底，避免 Run 还在但锚点先丢。
- `daemon.rs` 启动迁移后执行一次孤儿清理：
  ```sql
  DELETE FROM run_retry_anchors
  WHERE run_id NOT IN (SELECT run_id FROM job_runs)
  ```
- 三条保留策略都复用 `delete_runs`，因此超期、单 Job 超量、总量超量都会同步清理锚点。
- 清理只作用于终态 Run；`waiting` / `running` / `terminating` 的锚点不会被删除。
- 清理日志增加删除 Run 数与孤儿锚点数，便于核对。

## 7. 锚点计算细节

### 7.1 最新记录与出边

- `latest_steps`：按 `(activation_seq, retry_seq, created_at_ms)` 取每个 `step_id` 最后一条。
- `success_targets(step)`：该 step 的所有 `on_success` 出边目标；没有显式分支时按现有 `walk_edge` 语义取普通出边。
- `failure_targets(step)`：该 step 的所有 `on_failure` 出边目标。
- `cancelled`：无出边目标。
- `has_continuation`：存在至少一个目标为 OP 节点或 End。
- 目标节点是否为 OP 以 Workflow `nodes[].kind` 为准；Start / End 是系统节点。

### 7.2 终态 failed

遍历 `latest_steps`：

- `status=failed` 且无 `failure_targets` -> `failed_no_outgoing`。
- `status=timeout` 且无 `failure_targets` -> `timeout_no_outgoing`。
- `status=success` 且无 `success_targets` 且未到 End -> `success_no_outgoing`。
- `status=cancelled`：仅当 `cancel_mode=force` 时作为 `cancelled_running`；普通 failed Run 不应出现。
- 有出边但目标全部不是 OP/End（数据异常）按无出边处理。

### 7.3 终态 cancelled - graceful

输入：`cancel_requested` 的最新 step + `cancel_frontier`。

1. 对每个 `cancel_requested` step：
   - `success`：对每个 `success_targets` 中的 OP 目标，若 `latest_steps` 无该 step 记录，生成 `cancelled_successor` 合成锚点。
   - `failed` / `timeout`：对每个 `failure_targets` 中的 OP 目标，若无记录，生成 `cancelled_successor`；若没有可用失败目标，自身生成 `failed_no_outgoing` / `timeout_no_outgoing`。
   - `cancelled`：自身生成 `cancelled_running`。
   - `running`：说明 Run 尚未真正终态；不生成，等下次 finalize。
2. 对 `cancel_frontier` 中每个 OP 节点：
   - 若 `latest_steps` 无记录，生成 `cancelled_successor` 合成锚点。
3. 对全部 latest 中 failed/timeout 且无出边的节点补充自身锚点。
4. 对全部 latest 中 success 且无出边、未到 End 的节点补充 `success_no_outgoing`。
5. 去重、排序。

### 7.4 终态 cancelled - force

1. `running_step_ids` 中每个 step -> `cancelled_running`。
2. 全部 latest 中 failed/timeout 且无出边 -> 对应锚点。
3. 全部 latest 中 success 且无出边、未到 End -> `success_no_outgoing`。
4. 不添加任何 running 节点的后继。
5. 去重、排序。

### 7.5 合成锚点元数据来源

普通取消的直接后继没有 step 记录，但 `run_retry_anchors` 需要 `op_id`、`op_version`、`op_name`。合成锚点按以下顺序解析：

1. `op_id`：取 Workflow 节点定义中的 `opId`；缺失时退回 `step_id`，保证非空。
2. `op_version`：取 Workflow 节点的 `opVersion`；缺失按 `1`。
3. `op_name`：优先取当前 OP 定义名称；OP 已删除或读取失败时，取 Workflow 节点的 `label`；`label` 也为空时取 `step_id`。
4. 以上兜底不阻断终态写入：合成锚点即使 OP 已删除，也要落库并参与重试；重试执行时由 Engine 按当前 Workflow 节点重新解析 OP，解析失败按节点失败处理。
5. 合成锚点的 `synthetic=1`，`status='cancelled'`，`reason='cancelled_successor'`，`activation_seq` 取取消时最后一条已完成 step 的 `seq`，`sort_order` 按 Workflow 节点顺序。

### 7.6 排序与去重

- 按 Workflow `nodes` 数组顺序生成 `sort_order`；Start/End 不参与锚点。
- 同一 `step_id` 多次命中时保留优先级最高的原因：
  1. `cancelled_running`
  2. `cancelled_successor`
  3. `failed_no_outgoing`
  4. `timeout_no_outgoing`
  5. `success_no_outgoing`
- 未知 step_id 排在已知节点之后，按 step_id 字典序。

### 7.7 重试范围

- `downstream_scope` 从每个锚点 step_id 出发，沿 Workflow 所有出边 BFS。
- 只把 `kind=op` 的节点加入返回集合；End 用于遍历但不派发。
- 锚点本身加入集合。
- 复制 success 时排除集合内全部 step_id。
- `drive_wf` 在 `resume_nodes` 非空时只派发 `retry_scope` 内节点；`resume_nodes` 为空时保持原全图调度。

## 8. Engine 调度改造

### 8.1 `LiveRun` 扩展

```rust
pub struct LiveRun {
    pub cancel: AtomicBool,
    pub reason: Mutex<Option<&'static str>>,
    pub force_pending: AtomicBool,
    pub dispatch_gate: RwLock<()>,
    pub active_nodes: Mutex<HashSet<String>>,
    pub frontier_nodes: Mutex<Vec<String>>,
    pub cancel_frontier: Mutex<Vec<String>>,
}
```

- `active_nodes`：spawn 前插入，join 后移除。
- `frontier_nodes`：每轮 ready 计算后覆盖写入。
- `cancel_frontier`：`run_terminate` 在 cancel 前写入 active ∪ frontier 快照。

### 8.2 `drive_wf` 多锚点恢复

1. 读取 `parse_retry_step_ids(run)`。
2. `resume_nodes` 为空：原逻辑，Start 出边激活，全图调度。
3. `resume_nodes` 非空：
   - `retry_scope = downstream_scope(...)`。
   - 为每个 `resume` 节点的所有入边写入 activated。
   - 从新 Run 中复制的 `success` step 记录重建出边状态：按 step 的 `success_targets` 写入 activated/dropped。
   - `ready` 只接受 `retry_scope` 内节点。
   - 非 resume 且已有记录的节点跳过。
   - 非 `retry_scope` 节点即使无记录也不派发。
4. 调度、AND-join、循环、wave、cancel 检查保持现有逻辑。
5. 锚点节点重新执行时，使用新 Run 的新记录，不复用旧锚点记录。

### 8.3 节点超时

- `run_node_once` 对 Workflow 节点超时：
  - 返回 `status=timeout`；
  - 不设置 `timeout_step_id`；
  - 不设置 `live.cancel`、不写 `reason=timeout`。
- 独立 OP 运行（Run 的 target 是 op，不是 workflow）仍保留现有超时行为：设置 `timeout_step_id`、触发该 OP Run 超时收敛。
- Workflow 内的 op 节点超时按 Workflow 节点规则处理，不设置 `timeout_step_id`，不触发整 Workflow 超时。
- `drive_wf` 删除 `timeout_hit` 整个 Run 取消分支。
- `walk_edge`：
  - `failed` / `timeout` 均按失败出边激活；
  - 无 activated 出边时置 `run_failed=true`；
  - 有失败出边接住时继续。
- Workflow 最终 `failed`，`terminated_by="error"`；不再写 `status=timeout`。

## 9. API 层改造

### 9.1 列表

- `runs_list` 用 `retry_anchors_by_run_ids` 批量取锚点。
- `can_retry_check_with` 改为接收 `anchors`，不再接收 `has_failed`。
- `failedStep` 由锚点派生，保留字段。
- `retryAnchors` / `retryStepIds` 写入每个列表项。

### 9.2 详情

- `run_get` 读取 Run（含锚点），加载 wf/job，调用 `retry::can_retry`，附加：
  - `canRetry`、`canRetryReason`；
  - `retryAnchors`、`retryStepIds`（`run_json` 已带，确保存在空数组）。
- 详情轮询只读数据库，不额外发 HTTP。

### 9.3 `can-retry`

- `run_can_retry` 读取 Run + 锚点 + wf/job，返回完整锚点信息。
- 不再用 `has_failed` 判断。

### 9.4 `retry`

1. 读取 Run + 锚点。
2. `can_retry` 校验；失败返回 409。
3. 读取 wf/job；创建新 Run。
4. 计算 `downstream_scope`。
5. 事务内：
   - 更新新 Run `retry_from_run_id`、`retry_from_step_id`、`retry_from_step_ids`；
   - `copy_success_steps` 排除 scope。
6. 事务失败：将新 Run 置 `cancelled`（`terminated_by=error`），返回 500，避免留下无意义的 waiting Run。
7. `spawn_run`。

`copy_success_steps` 签名：

```rust
fn copy_success_steps(
    conn: &Connection,
    src_run: &str,
    dst_run: &str,
    excluded: &HashSet<String>,
) -> Result<(), String>;
```

- 复制所有 `status=success` 且 `step_id` 不在 `excluded` 的记录。
- 保留原 `activation_seq` / `retry_seq`、inputs/outputs、时间字段。
- `cancel_requested` 使用默认 0。

## 10. UI 设计

### 10.1 重试弹窗

替换现有单个“失败节点/失败原因”与固定单选：

```html
<div class="summary">
  <div><span class="k">执行时间:</span><span class="v" id="retryExecTime">-</span></div>
  <div><span class="k">重试起点:</span><span class="v" id="retryAnchorCount">0 个</span></div>
</div>
<div class="retry-anchor-list" id="retryAnchorList"></div>
<div class="retry-hint">这些节点及其后续会重新执行，之前的成功记录会保留。</div>
```

每个锚点行：

- 节点名称；
- 状态徽标：失败 / 超时 / 已取消 / 成功但无后续；
- 成因文案。

文案映射：

| reason | 文案 |
| --- | --- |
| `failed_no_outgoing` | 失败，无可用失败分支 |
| `timeout_no_outgoing` | 超时，无可用失败分支 |
| `cancelled_running` | 运行中被终止 |
| `cancelled_successor` | 取消后被阻断 |
| `success_no_outgoing` | 成功但无后续 |

- 多锚点按后端数组顺序展示（已按拓扑顺序）。
- 保留“版本使用”单选；移除“从失败节点开始重试”的假选项。

### 10.2 运行历史

- `failedNodeText` 改为优先使用 `run.retryAnchors`：
  - 0 个：`-`；
  - 1 个：节点名；
  - 2-3 个：`A、B`；
  - 超过 3 个：`A、B 等 N 个`。
- 重试按钮只对 `failed` / `cancelled` 且 `canRetry=true` 显示；空锚点禁用并提示。
- `failedStepOf` 保留兼容：优先返回第一个 failed/timeout 锚点；没有则回退旧 `failedStep` / steps。

### 10.3 执行详情

- `renderWfRunStatus`：
  - `failed`：显示“执行失败。重试起点: A、B”；无锚点显示“没有可重试的阻塞节点，可使用重跑。”
  - `cancelled`：显示“执行已取消。重试起点: A、B”；无锚点显示同上。
  - `timeout`：保留旧超时提示。
- `createWfNodes` / `applyWfNodeStates`：
  - 构建 `anchorMap = retryAnchors by stepId`。
  - 有 step 记录：状态取记录，`retryAnchor=true`。
  - 无记录但 anchorMap 命中：状态取锚点 status（通常 `cancelled`），`anchorOnly=true`，不置灰。
  - 无记录且无锚点：`noRecord=true`，`waiting`。
- 画布状态：
  - `EXEC_STATUS_MAP` 增加 `cancelled: { cls:'st-cancel', text:'⊘ 已取消' }`。
  - `nodeStatus` 对 `n.retryAnchor` 追加 ` · 重试起点`。
  - `edgeDashed`：`to.status === 'waiting' || to.anchorOnly`。
  - `onNodeClick`：`anchorOnly` 直接返回，避免打开无记录详情。
- `workflow-canvas.js`：
  - `buildNodeEl` 对 `n.retryAnchor` 增加 `retry-anchor` class。
  - 运行态更新时 `classList.toggle('retry-anchor', !!n.retryAnchor)`。
- CSS：
  - `.dag-node.st-cancel` 边框/文字使用灰色或橙色取消色。
  - `.dag-node.retry-anchor` 增加高亮描边，不改变节点尺寸。

### 10.4 `api.js`

- 新增 `retryAnchorsOf(run)`、`anchorMapOf(run)`。
- `canRetryOf`：
  - 只接受 `failed` / `cancelled`；
  - 若 `run.retryAnchors` 已返回，要求非空；
  - 未返回锚点时返回“正在检查重试条件…”，等待 `/can-retry` 权威结果。
- `canRetryInfo` 返回 `{ok, reason, anchors}`，缓存锚点。
- `failedStepOf` 锚点优先，保留旧字段回退。

## 11. 技术选型与理由

### 11.1 独立锚点表 vs `job_runs` JSON

- 选择独立表：列表可批量查询、详情可按 Run 查询、主键天然去重、后续统计方便。
- 否决 `job_runs` 存 JSON：列表批量解析成本高，无法用 SQL 按锚点过滤，容易出现半写入。

### 11.2 多锚点恢复 vs 单锚点循环

- 选择 `retry_from_step_ids` 数组 + 一次 `drive_wf` 恢复：保持并行/汇合语义。
- 否决“逐个锚点串行重试”：会破坏原 DAG 的并行关系，且会产生多个 Run。

### 11.3 复制 success 排除 scope vs 只排除锚点

- 选择排除整个 `retry_scope`：防止锚点下游旧成功记录让节点被跳过，导致“重试了但没真正执行”。
- 否决只排除锚点：下游 success 记录会被 `node_has_records` 跳过，重试失效。

### 11.4 取消前沿快照 vs 终态反推

- 选择 `active_nodes` + `frontier_nodes` + `cancel_requested` 快照：能准确知道取消瞬间哪些节点在跑、哪些已就绪。
- 否决仅靠最终 step 记录反推：普通取消的直接后继通常没有记录，无法定位。

### 11.5 节点超时按失败出边 vs 整 Run 超时

- 选择节点超时按失败出边处理：符合“只有节点有超时、Workflow 不应有 timeout 终态”的口径。
- 否决保留整 Run 超时：会绕过失败分支，且与新锚点语义冲突。

## 12. 异常处理与降级

- 锚点计算失败（Workflow 缺失、图数据异常）：Run 仍写终态，锚点为空，`canRetry=false`；记录 error 日志。
- 终态事务失败：`engine_finalize` 返回 0，Run 保持原状态；由后续调度/恢复重试，不写半成品锚点。
- 强制终止 kill 失败：Run 进入 `terminating`，不写终态锚点，返回 `FORCE_TERMINATE_FAILED` 详情。
- 重试复制 success 失败：新 Run 置 `cancelled`，返回 500，不 spawn。
- 列表锚点批量查询失败：整个列表请求 500，不返回缺失锚点的半成品；避免 UI 误判不可重试。
- 详情锚点查询失败：`run_get` 返回 500；不做“无锚点”降级，避免把可重试 Run 误判。
- 锚点清理失败：`cleanup_history` 记录错误但不阻断 Run 删除；启动孤儿清理兜底，避免孤儿长期累积。
- UI 未拿到锚点：显示“正在检查重试条件…”，不自行判定可重试。

## 13. 性能与容量

- 锚点表每个 Run 最多 O(节点数) 行，通常 < 100。
- 列表每页 10 条，一次批量查询锚点；无 N+1。
- 详情一次查询锚点 + 一次 steps；轮询不增加 HTTP。
- 锚点计算 O(V+E)，只在终态执行一次。
- `downstream_scope` O(V+E)，只在重试创建时执行一次。
- `drive_wf` 多锚点恢复增加一次出边重建和集合判断，复杂度 O(V+E)，不改变调度复杂度量级。
- 不新增定时任务、后台线程。

## 14. 安全与权限

- 沿用现有本地 daemon 的访问模型，不新增认证/授权入口。
- 锚点只由服务端计算；`POST /retry` 忽略客户端锚点字段，防止篡改。
- UI 展示节点名、错误信息时继续使用 `escText`，避免 HTML 注入。
- 锚点表通过 `run_id` 外键级联删除，Run 删除后不残留。
- 不记录敏感入参/出参到锚点表；只存 step/op 标识和原因。

## 15. 兼容性与迁移

- 新建库：`schema.sql` 直接包含新表/新列。
- 存量库：`daemon.rs` 启动时 `ensure_column`，幂等。
- 旧 Run：
  - 没有锚点记录，`canRetry=false`；
  - 使用“重跑”；
  - 不自动回填，避免用新语义改写历史。
- 旧 `timeout` Run：
  - 保持 `timeout` 状态；
  - `canRetry=false`；
  - UI 保留旧超时提示。
- 旧 `retry_from_step_id`：
  - 继续读取；
  - 新 Run 同时写 `retry_from_step_ids`；
  - 旧客户端仍可看到单值。
- 旧 `step_records`：
  - `cancel_requested` 默认 0；
  - 旧记录不会被误判为普通取消前沿。
- 回滚：
  - 代码回滚后新表/新列不影响旧代码读写（旧代码 `SELECT *` 会忽略新列）；
  - 新 Run 的 `retry_from_step_ids` 旧代码不读，回退到 `retry_from_step_id` 单锚点。

## 16. 可测性与可观测性

### 16.1 测试切入点

- `src/retry.rs` 纯函数：用构造的 Run/Workflow/Step 数据覆盖锚点矩阵，包括合成锚点的 OP 存在/删除/字段缺失兜底。
- `src/repo/run.rs`：临时 SQLite，验证事务、批量查询、级联删除。
- `src/repo/retention.rs`：超期、单 Job 超量、总量超量均删除对应锚点；孤儿锚点启动清理。
- `src/api/run.rs`：现有 API 测试 harness，验证列表/详情/重试。
- `tests/ui/`：Playwright 验证弹窗、列表、画布。
- 现有 `tests/fixtures/tc_x3/wf_tc_fail.zip` 与 `retry_demo_3nodes` 可复用。

### 16.2 日志与事件

- `engine_finalize` 记录：
  - `run_id`、终态、`cancel_mode`、锚点数量、锚点 stepId 列表。
- `record_engine_event` 的 terminate 事件 details 增加：
  - `retryAnchors`（stepId/status/reason 精简数组）。
- `run_retry` 记录：
  - 源 Run、新 Run、锚点数量、`retry_step_ids`。
- 错误路径记录 error 日志，不吞异常。

### 16.3 验证口径

- `cargo test` 全部通过。
- `cargo clippy` 无新增 warning（若项目启用）。
- `pytest tests/ui/test_x5.py -q`、`tests/ui/test_history.py`、`tests/ui/test_workflow.py`、`tests/ui/test_exec.py` 回归通过。
- 手工验证：三节点失败 Workflow、平行双失败、普通取消、强制终止、成功死路。

## 17. 风险与设计结论

### 17.1 风险

1. **全局死锁无节点致因**：锚点按单节点出边判定，不求解全局可调度性；若汇合死锁但每个节点都有出边，锚点可能为空，Run 不可重试。按 proposal 口径，这类 Run 使用重跑。
2. **取消瞬间竞态**：`active_nodes` / `frontier_nodes` 快照与 Engine 实际派发存在毫秒级窗口；设计用 `cancel_requested` + 前沿快照双重兜底，仍可能有极窄窗口漏标。需在 UI 测试中覆盖“取消时刚好 ready”。
3. **多锚点恢复的出边重建**：复制 success 后如果出边状态重建不完整，汇合节点可能不触发。设计用“复制记录出边重建 + 锚点入边激活”双保险，仍需集成测试覆盖汇合。
4. **旧 Run 不可重试**：存量 failed/cancelled Run 没有锚点，升级后按钮置灰。已确认接受“旧 Run 用重跑”，不回填旧锚点。
5. **节点超时语义变更**：原本 Workflow 超时会整体取消，改为失败出边后，依赖“整 Run 超时”的旧用例/用户预期需要同步。
6. **成功死路 UI 表达**：状态仍是 success，容易与普通成功混淆；需要 `retry-anchor` 高亮和“成功但无后续”文案。

### 17.2 设计结论（已定稿）

以下已在设计确认中定稿，实施时不再变更：

1. 普通取消且 Workflow 处于 `waiting`、无运行中节点：锚点为空、不可重试，使用重跑。
2. 一个运行中节点有多个直接后继：全部标记为锚点、全部恢复。
3. 直接后继是汇合节点、其他前驱未完成：按各完成节点的激活出边取直接目标，去重，不递归到汇合节点之后。
4. 锚点持久化：独立 `run_retry_anchors` 表。
5. 存量 `timeout` Run：不转换、不允许重试。
6. `run_get` 直接返回 `canRetry` 和锚点。
7. 成功死路锚点：状态保持 `success`，UI 显示“成功 · 重试起点”。

## 18. 与既有需求的交叉影响

- 修改 `20261208-1314_强制终止运行` 中“can-retry 不因强制终止改变”的旧口径：强制终止现在会写 `cancelled_running` 锚点。
- 修改 `20261205-2257_优化界面展示` 中“不改重试/重跑逻辑”的边界：本次会改重试入口与执行详情画布状态。
- 上述旧需求文档只追加“被本需求修订”的交叉引用，不回写旧结论。

## 19. 补充（2026-12-14）：列表页重试入口的懒加载适配

- 缺陷根因：`openRetry(runId)` / `openRerun(runId)` 从 `RUN_BY_ID[runId]` 取 Run，而懒加载契约下列表分页数据不进该缓存（`api.js`：RUNS 仅保存详情 upsert）——列表场景必为 undefined，判定函数返回「Run 不存在」并 alert；列表按钮可用性来自行内 `canRetry` 字段，与点击链路数据源不一致。
- 修复：新增 `ensureRunCached(runId, onReady)`——缓存未命中先 `GET /api/runs/{id}`（响应自动 upsert 进 `RUN_BY_ID`）再回调；`openRetry` / `openRerun` 改回调式。
- `openRetry` 补充分支：详情 Run 不带 `canRetry` 布尔时先 `GET /api/runs/{id}/can-retry` 写入 `canRetryCache` 再渲染弹窗；锚点经 `canRetryInfo` 的缓存回填逻辑进入 Run 数据。
- 测试：`tests/ui/test_runs.py::test_tc_r4_retry_and_rerun_from_list`——真实执行失败 workflow（`failed_no_outgoing` 锚点）与成功 OP run，列表页分别点击重试/重跑，断言弹窗出现、锚点列表非空、全程无「Run 不存在」类 alert。
- 实施注意：OP 单次执行 `POST /api/ops/{id}/execute` 必须带 `clientId`，否则 404 `CLIENT_NOT_FOUND`。
