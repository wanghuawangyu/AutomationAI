# 后端 CRUD —— OP 管理

> 来源：`proposal-02-后端设计.md` 第 3.2 节、第 4.1 节（独立拆分，内容原样迁移）
> 配套文档: `proposal-01-界面设计.md`、`proposal-02-后端设计.md`
> 配套建表脚本: `schema.sql`

---

### 3.2 OP 管理

| 方法 | 路径 | 请求 Body | 响应 | 说明 |
|-|-|-|-|-|
| GET | `/api/ops` | - | 分页列表 | 支持 keyword/type；不含重字段 |
| GET | `/api/ops/options` | - | 分页摘要 | OP 库/选择器；默认 1000 条/页 |
| GET | `/api/ops/{opId}` | - | OP | 详情 |
| POST | `/api/ops` | OP | OP | 创建, 默认 version=1 |
| PUT | `/api/ops/{opId}` | `{op, bumpVersion:bool}` | OP | 更新, bumpVersion=true 时 version+1 |
| DELETE | `/api/ops/{opId}` | - | `{ok:true}` | 删除, 被 Workflow 引用时 409 |
| POST | `/api/ops/{opId}/execute` | `{clientId, inputs, workspace}` | `{runId}` | 单次执行 (virtual Job) |
| POST | `/api/ops/{opId}/export` | - | `{yaml: "..."}` | 返回 YAML 内容, 前端写文件 |
| POST | `/api/ops/import` | `{yaml: "..."}` | OP | 从 YAML 创建 |

**OP 对象**：
```json
{
  "opId": "...",
  "name": "check_tests",
  "type": "prompt",
  "description": "运行测试并报告结果",
  "content": "在当前工作区运行测试...",
  "timeoutSeconds": 300,
  "interactive": false,
  "version": 2,
  "inputs": [{"name":"cmd","type":"string","required":true,"default":null,"description":"测试命令"}],
  "outputs": [{"name":"passed","type":"string","description":"是否通过"}],
  "createdAtMs": "...",
  "updatedAtMs": "..."
}
```

**业务规则**：
- `name` 全局唯一。
- 保存时 `bumpVersion=false`（默认覆盖当前版本）；`bumpVersion=true` 时 version+1。
- 版本升级后，引用该 OP 的 Workflow 节点自动标记 needsUpdate（动态计算，不持久化）。

**OP 对象字段说明**：

| 字段 | 类型 | 说明 |
|-|-|-|
| opId | string(32 位 UUID) | 系统生成，界面不感知 |
| name | string | 全局唯一，界面展示；**边界：长度 ≤ 512 字符，字符集不限（任意 UTF-8 字符）** |
| type | enum | `prompt` / `bash` / `python` / `powershell` |
| description | string \| null | 描述 |
| content | string | OP 正文（脚本 / prompt 内容） |
| timeoutSeconds | integer | 超时秒数，只属于 OP，默认 60 |
| interactive | boolean | 占位，恒为 false，界面不暴露 |
| version | integer | 版本号，默认 1 |
| inputs | OpInput[] | 入参定义：`[{name, type:"string", required, default, description}]` |
| outputs | OpOutput[] | 出参定义：`[{name, type:"string", description}]` |
| createdAtMs | string | 创建时间（毫秒时间戳字符串） |
| updatedAtMs | string | 更新时间 |

---

### 3.2.0 通用约定

> 以下为 OP 管理全部 API 的完整 HTTP 定义。通用约定：
> - 基础路径 `/api`；路径参数中的 `opId` 为 32 位无连字符 UUID；**路径参数格式非法**（非 32 位无连字符 UUID）→ 400 `VALIDATION_ERROR`。
> - 时间字段 JSON 中统一为 string（毫秒时间戳）。
> - 列表分页 `page` / `pageSize`（`pageSize` ∈ 1~1000，默认 10）。
> - 错误响应统一格式 `{"error":{"code":"...","message":"..."}}`。

**字段命名 ↔ 数据库列映射**（API 字段 camelCase ↔ `schema.sql` 列 snake_case，按 `schema.sql` §2 ops 全列对齐）：

| API 字段 | 数据库列 | 说明 |
|-|-|-|
| `Op.opId` | `ops.op_id` | 主键，32 位 UUID |
| `Op.name` | `ops.name` | 全局唯一；长度 ≤ 512 字符，任意 UTF-8 字符 |
| `Op.type` | `ops.type` | prompt/bash/python/powershell |
| `Op.description` | `ops.description` | 可空 |
| `Op.content` | `ops.content` | OP 正文（脚本/prompt 内容） |
| `Op.timeoutSeconds` | `ops.timeout_seconds` | 超时秒数，只属于 OP，默认 60 |
| `Op.interactive` | `ops.interactive` | 占位字段，默认 false，界面不暴露 |
| `Op.version` | `ops.version` | 版本号，默认 1 |
| `Op.inputs` | `ops.inputs` | 入参定义，JSON 数组 |
| `Op.outputs` | `ops.outputs` | 出参定义，JSON 数组 |
| `Op.createdAtMs` | `ops.created_at_ms` | 毫秒时间戳 |
| `Op.updatedAtMs` | `ops.updated_at_ms` | 毫秒时间戳 |

---

### 3.2.1 GET /api/ops —— OP 列表

**功能说明**：支撑 OP 列表页的展示与过滤。支持 `keyword` 模糊匹配（name / type / description）、`type` 类型过滤、分页与排序；列表项用于选择要执行或编辑的 OP。

**路径参数**：无

**查询参数**：

| 参数 | 位置 | 类型 | 必填 | 默认 | 说明 |
|-|-|-|-|-|-|
| page | query | integer | 否 | 1 | 页码 |
| pageSize | query | integer | 否 | 10 | 每页条数，∈ 1~1000 |
| keyword | query | string | 否 | - | 模糊匹配 name / type / description |
| type | query | string | 否 | - | 按类型过滤：prompt/bash/python/powershell |
| sort | query | string | 否 | `-createdAtMs` | 排序字段：name/type/createdAtMs/updatedAtMs，`-` 前缀降序 |

**请求体**：无

**成功响应 `200 OK`**：

```json
{ "items": [ OP, ... ], "total": 23, "page": 1, "pageSize": 10 }
```

**错误响应**：400 `VALIDATION_ERROR`（pageSize/type/sort 取值非法）。

---

### 3.2.2 GET /api/ops/{opId} —— OP 详情

**功能说明**：查询单个 OP 的完整定义（含 content / inputs / outputs / version）。用于编辑界面加载现有 OP 回填表单，以及执行前查看配置。

**路径参数**：`opId`（string，32 位 UUID，必填）

**查询参数**：无　**请求体**：无

**成功响应 `200 OK`**：单个 OP 对象（结构见 3.2 节）。

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | opId 格式非法 |
| 404 | `OP_NOT_FOUND` | opId 不存在 |

---

### 3.2.3 POST /api/ops —— 创建 OP

**功能说明**：新建 OP，`name` 全局唯一，`version` 初始为 1，时间戳由后端生成。创建成功后即可被 Workflow 节点引用或单次执行。

**路径参数**：无　**查询参数**：无

**请求体** `OpCreateRequest`（不含 `opId` / `version` / `createdAtMs` / `updatedAtMs`，后端生成 version=1）：

```json
{
  "name": "check_tests",
  "type": "prompt",
  "description": "运行测试并报告结果",
  "content": "在当前工作区运行测试...",
  "timeoutSeconds": 300,
  "inputs": [{"name":"cmd","type":"string","required":true,"default":null,"description":"测试命令"}],
  "outputs": [{"name":"passed","type":"string","description":"是否通过"}]
}
```

| 字段 | 类型 | 必填 | 说明 |
|-|-|-|-|
| name | string | 是 | 全局唯一 |
| type | enum | 是 | prompt/bash/python/powershell |
| content | string | 是 | OP 正文 |
| description | string \| null | 否 | 描述 |
| timeoutSeconds | integer | 否 | 默认 60（秒） |
| inputs | OpInput[] | 否 | 默认 `[]` |
| outputs | OpOutput[] | 否 | 默认 `[]` |

**成功响应 `200 OK`**：返回已创建的 OP（含后端生成的 id、version=1、时间戳）。

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | name 为空或超 512 字符、content 为空、type 非法、inputs/outputs 结构非法 |
| 409 | `OP_NAME_EXISTS` | name 已存在 |

---

### 3.2.4 PUT /api/ops/{opId} —— 更新 OP

**功能说明**：更新 OP 内容。`bumpVersion=false` 覆盖当前版本、`bumpVersion=true` 升版本；升版本后引用该 OP 的 Workflow 节点自动标记 needsUpdate（动态计算，不持久化）。

**路径参数**：`opId`（32 位 UUID，必填）

**查询参数**：无

**请求体** `{ op, bumpVersion }`：

```json
{
  "bumpVersion": false,
  "op": {
    "name": "check_tests",
    "type": "prompt",
    "description": "运行测试并报告结果",
    "content": "修改后的正文...",
    "timeoutSeconds": 300,
    "inputs": [{"name":"cmd","type":"string","required":true,"default":null,"description":"测试命令"}],
    "outputs": [{"name":"passed","type":"string","description":"是否通过"}]
  }
}
```

| 字段 | 类型 | 必填 | 说明 |
|-|-|-|-|
| bumpVersion | boolean | 是 | `false`=覆盖当前版本；`true`=version+1 |
| op | OpCreateRequest | 是 | 更新的内容（不含 id/version/时间戳） |

**成功响应 `200 OK`**：返回更新后的 OP 对象。

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | 请求体字段非法 |
| 404 | `OP_NOT_FOUND` | opId 不存在 |
| 409 | `OP_NAME_EXISTS` | 修改后的 name 与其他 OP 冲突 |

---

### 3.2.5 DELETE /api/ops/{opId} —— 删除 OP

**功能说明**：删除 OP。若该 OP 正被 **Workflow 节点**或 **Job.target（`kind=op`）**引用则返回 409 拒绝删除，避免产生悬挂引用（**与 Workflow 删除对称**，crud-03 3.3.5）。

**路径参数**：`opId`（32 位 UUID，必填）

**查询参数**：无　**请求体**：无

**成功响应 `200 OK`**：`{ "ok": true }`

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | opId 格式非法 |
| 404 | `OP_NOT_FOUND` | opId 不存在 |
| 409 | `OP_REFERENCED` | 该 OP 正被 **Workflow 节点**或 **Job.target（`kind=op`）**引用，删除被拒绝 |

---

### 3.2.6 POST /api/ops/{opId}/execute —— 单次执行 OP

**功能说明**：对单个 OP 发起一次独立执行（virtual Job）——**异步触发即返回**：创建 JobRun 返回 `{runId}` 后接口即结束，Run 在后台跑完，完成后用 runId 自动更新运行历史。用于 OP 的独立调试与试运行。

**路径参数**：`opId`（32 位 UUID，必填）

**查询参数**：无

**请求体**：

```json
{
  "clientId": "a1b2c3d4e5f67890abcdef1234567890",
  "inputs": {"cmd": "npm run test"},
  "workspace": "/path/to/workspace"
}
```

| 字段 | 类型 | 必填 | 说明 |
|-|-|-|-|
| clientId | string(32 位 UUID) | 是 | 执行所用 Client；**须与 OP.type 匹配**（如 bash 类 OP 须由 bash 类 Client 执行；prompt 类 OP 须由 prompt 类 Client 执行）；不匹配 → 400 `CLIENT_TYPE_MISMATCH` |
| inputs | object | 否 | 入参名值对，name 须匹配 OP.inputs |
| workspace | string | 是 | 工作区路径 |

**成功响应 `200 OK`**：

```json
{ "runId": "a1b2c3d4e5f67890abcdef1234567890" }
```

> 执行流程见 4.1（按 clientId 查询 Client 实例 → 解析入参 → 组装 OpRunRequest → TaskRunner.add_op 投递即结束）。

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | clientId/workspace 缺失、inputs 含未定义参数、id 非法 |
| 400 | `CLIENT_TYPE_MISMATCH` | **client.type 与 op.type 不匹配**（bash/python/powershell/prompt 须同类对应；如 bash 类 OP 指定了 prompt 类 Client） |
| 404 | `OP_NOT_FOUND` / `CLIENT_NOT_FOUND` | OP 或 Client 不存在 |
| 409 | `CONCURRENCY_CONFLICT` | 全局 waiting 队列达 settings `job_queue_waiting_max`（默认 20、可调、上限 1000）上限（单次执行也走创建 job_runs 入口，统一检查；见 crud-04 3.4.6 #3） |

---

### 3.2.7 POST /api/ops/{opId}/export —— 导出 OP 为 YAML

**功能说明**：导出 OP 为 YAML 文本并返回，前端将内容写入所选目录，用于 OP 的备份与迁移。

**路径参数**：`opId`（32 位 UUID，必填）

**查询参数**：无　**请求体**：无

**成功响应 `200 OK`**：

```json
{ "yaml": "name: check_tests\nversion: 2\n..." }
```

| 响应字段 | 类型 | 说明 |
|-|-|-|
| yaml | string | YAML 文本内容（前端写入所选目录） |

**默认文件名（前端预填，允许用户自定义）**：`op-<name>-v<version>.yaml`（name 为 OP 名称、version 为当前版本号；如 `op-check_tests-v2.yaml`）。前端落盘前仅拒绝含 `/`、`\`、`..` 的文件名——文件名校验规则与运行历史导出一致（D5 适用范围=**全部导出**，见 crud-05 3.5.10）。

**OP YAML 格式规范（导出 / 导入共用，字段以 3.2「OP 对象」为准）**：

| YAML 字段 | 类型 | 必填 | 说明 |
|-|-|-|-|
| name | string | 是 | 全局唯一 |
| type | enum | 是 | `prompt` / `bash` / `python` / `powershell` |
| description | string | 否 | 描述 |
| content | string | 是 | OP 正文（脚本 / prompt 内容）；多行文本以 YAML 块标量（`\|`）表示 |
| timeoutSeconds | integer | 否 | 超时秒数，缺省 60 |
| interactive | boolean | 否 | 占位，恒为 false |
| version | integer | 是 | 当前版本号（导出时快照；导入时沿用） |
| inputs | list | 否 | 入参定义 `[{name, type:"string", required, default, description}]` |
| outputs | list | 否 | 出参定义 `[{name, type:"string", description}]` |

> **不入 YAML**：`opId` / `createdAtMs` / `updatedAtMs`——导入时由后端重新生成 / 创建（`opId` 由名称锚重映射，见 3.2.8 / crud-03 3.3.9）。`content` 多行时导出为块标量（`\|`），导入解析后还原为 `OP.content`。

**完整样例**：

```yaml
name: check_tests
type: bash
description: 运行测试并报告结果
version: 2
timeoutSeconds: 300
interactive: false
content: |
  echo "running tests"
  pytest --quiet
inputs:
  - name: cmd
    type: string
    required: true
    default: null
    description: 测试命令
outputs:
  - name: passed
    type: string
    description: 是否通过
```

**错误响应**：404 `OP_NOT_FOUND`。

---

### 3.2.8 POST /api/ops/import —— 从 YAML 导入 OP

**功能说明**：从 YAML 文本解析并创建 OP，用于 OP 从外部迁移导入；若同名 OP 已存在返回 409（导入冲突）。YAML 字段按 3.2.7「OP YAML 格式规范」解析——`type` / `content` 缺失或 `inputs` / `outputs` 结构非法 → 400 `VALIDATION_ERROR`；导入的 OP `version` **沿用包内值**（保真还原，`needsUpdate` 快照比对基准）。

**路径参数**：无　**查询参数**：无

**请求体**：

```json
{ "yaml": "name: check_tests\ntype: prompt\n..." }
```

| 字段 | 类型 | 必填 | 说明 |
|-|-|-|-|
| yaml | string | 是 | YAML 文本内容 |

**成功响应 `200 OK`**：返回导入创建的 OP 对象。

**错误响应**：

| 状态码 | code | 场景 |
|-|-|-|
| 400 | `VALIDATION_ERROR` | YAML 解析失败或字段非法（**name 超 512 字符**、**请求体字节数超 settings `op_import_max_bytes`**（默认 1 MiB，见 crud-06 一）等） |
| 409 | `OP_NAME_EXISTS` | 同名 OP 已存在（导入冲突） |

---

### 4.1 单次 OP 执行

**执行流程**（`POST /api/ops/{opId}/execute`，请求体 `{clientId, inputs, workspace}`）：

```text
POST /api/ops/{opId}/execute {clientId, inputs, workspace}
  │
  ├─ 1. 按 clientId 查询 Client 实例
  │     - 不存在 → 404 CLIENT_NOT_FOUND
  │     - Client.type 与 OP.type 不匹配 → 400 CLIENT_TYPE_MISMATCH (见 3.2.6 错误表)
  ├─ 2. 解析 OP 入参: 校验 required, 缺省项应用 default → 最终入参集
  ├─ 3. 组装 OpRunRequest (结构见 crud-05 4.6 Task Runner):
  │     run_id    = 后端生成的 runId (单次 OP 场景, virtual JobRun)
  │     client    = 步骤1查询到的 Client 实例
  │     op        = 当前 OP 定义
  │     inputs    = 步骤2解析后的入参集
  │     workspace = 请求传入的 workspace
  └─ 4. TaskRunner.add_op(req) → 返回 {runId}, 接口即结束
```

**要点**：
- **投递即结束**：本接口在调 `TaskRunner.add_op` 后即返回 `{runId}` 结束，**不等待执行、不返回执行结果**。后续的排队调度、调 `Executor::execute`、写 step_record、更新 job_run 终态、刷新界面状态，**全部由 Task Runner 自动完成**，OP 层不再参与。
- **默认状态等待中**：`add_op` 创建 JobRun 后即置为 `waiting(等待中)`；后台线程调度取出后转 `running(运行中)`，执行完到终态 `success/failed/timeout`；若其 **OP 步骤**仍未开始（step `waiting` 排队——**判定依据 = `step_records.status`，不看 `job_runs.status`**，故 job_run 已 `running` 但 step 仍在 waiting 排队时**允许**取消）则直接落 `cancelled`；**OP 步骤已开始执行（`step_records.status=running`）时 OP 为原子执行、无法中断——终止请求直接失败（409 `RUN_NOT_TERMINABLE`），界面提示「运行中的 OP 不可终止」，不存在 `terminating` 中间态**（终止语义见 crud-05 3.5.6 / 4.7：`terminating` 仅用于 Workflow Run 等在跑 OP 收敛的场景）。
- **界面状态刷新**：Task Runner 在状态变化时更新 JobRun 记录，前端通过运行历史（crud-05）轮询/刷新即可看到 waiting→running→终态 的实时状态，无需 OP 接口参与。
- **Executor 接收 Client 实例**：步骤 1 先把 `clientId` 解析为完整 Client 实例，随 `OpRunRequest` 传入 Task Runner（最终喂给 Executor）；Executor 据此选 run.xxx、组装命令、解析出参（若只传 id 无从得知 command/binaryPath/inputMode 等配置）。
- **client test 例外（不入队、不入历史）**：`POST /api/clients/{clientId}/test` 不走 Task Runner，在同一 Worker 任务内 `await` `Executor::execute`（对该 Worker 语义上阻塞，不占用额外线程）并实时返回，不建 JobRun/step_record、不进运行历史（见 crud-01 3.1.6）。

---

## 补充（2026-12-07）

### 3.2.9 [新增] OP 列表改为轻型查询

> 本节替代 3.2.1 的列表响应口径；3.2.1 原文保留作历史记录。详情接口 3.2.2 不变。

**功能说明**：`GET /api/ops` 只支撑 OP 管理列表的展示、搜索、类型筛选与分页；不返回正文、工作区等重字段；`inputs / outputs` 仅作为轻量元数据保留。展开详情、编辑、执行、复制时按 `opId` 请求 `GET /api/ops/{opId}` 取完整定义。

**列表项字段**：

| 字段 | 类型 | 说明 |
|-|-|-|
| `opId` | string | 32 位 UUID |
| `name` | string | OP 名称 |
| `type` | enum | prompt / bash / python / powershell |
| `description` | string \| null | 描述 |
| `version` | integer | 当前版本 |
| `timeoutSeconds` | integer | 超时秒数 |
| `updatedAtMs` | string | 毫秒时间戳 |

**列表不返回**：`content`、`workspace`、`interactive`、`createdAtMs`、`inputs`、`outputs`。

> 实现校正（2026-12-09）：分页改造后列表只返回 `opId / name / type / description / version / timeoutSeconds / updatedAtMs`。OP 库与 Job 目标选择改走 `GET /api/ops/options`（默认 `pageSize=1000`，同样不含 `content / workspace / inputs / outputs`）；拖拽生成节点、打开节点、选择 OP 入参时按 `opId` 调 `GET /api/ops/{opId}` 拉详情。

**成功响应**：

```json
{ "items": [OP_SUMMARY, ...], "total": 23, "page": 1, "pageSize": 10 }
```

**约束**：

- Repository 必须使用独立分页查询，先按 `keyword/type` 过滤，再 `COUNT(*)`，最后 `LIMIT/OFFSET`；不得先构造完整 OP 再删除字段。
- 列表查询不读取/解析 `content`、`workspace`、`inputs`、`outputs`。
- `GET /api/ops/options` 返回下拉摘要，默认 1000 条/页；不得被 `/api/ops/:id` 路由捕获。
- 详情接口仍返回完整 OP，供 `content`、入参、出参、工作区渲染。
- 前端初始化只调用一次 `GET /api/ops/options`；展开/编辑/执行/复制/拖拽节点再取详情。

**验收**：

1. 列表项不含上列“不返回”字段。
2. 列表仍能按名称、类型、描述正确展示与筛选。
3. 详情接口字段不变，编辑保存不丢正文/入参/出参。

### 3.2.10 [新增] 删除引用完整性加固

> 本节补充 3.2.5；原文的 409 `OP_REFERENCED` 口径不变，只加强实现位置与可消费信息。

**触发条件**（满足任一即拒绝）：

- `workflow_nodes.op_id` 等于待删除 `opId`（任一 Workflow 的任一节点）。
- 任一 `jobs.target` 满足 `kind=op` 且 `opId` 等于待删除 `opId`。

**行为**：

- `DELETE /api/ops/{opId}` → `409`，错误码 `OP_REFERENCED`。
- `message` 返回引用方名称，并明确仅可修改，例如：`OP 正被 Workflow「wf-a」、Job「job-b」引用，不能删除；请先解除引用，或仅修改 OP 定义`。
- OP 记录及 Workflow / Job 引用保持不变，不级联删除。
- 同一 OP 的 `PUT /api/ops/{opId}` 正常通过；被引用不限制修改。

**实现约束**：

- 引用检查与 DELETE 位于 `repo::delete_op`，在同一数据库连接和互斥锁内完成。
- Job 引用统一调用 `repo::jobs_referencing("op", opId)`，不得用完整 Job 对象列表代替。
- 引用查询出错返回 500，不得吞掉错误后继续删除。

**验收**：

1. 仅被 Workflow 节点引用：删除 409，消息含 Workflow 名称；OP 仍存在且可修改。
2. 仅被 Job 引用：删除 409，消息含 Job 名称；OP 仍存在。
3. 无引用：删除 200，随后 GET 404。
4. 引用检查失败时不会误删。
