# CLI 新增子命令 —— 需求提案

## 1. 背景

当前 CLI 只有 `start`、`status`、`version` 三个入口，日常管理仍依赖浏览器页面或直接调用 HTTP 接口。系统已经具备 Client、OP、Workflow、Job 和运行历史的完整后端 API，但缺少一套可在终端完成查询、执行、导入导出和运行控制的命令。

原设计文档 `proposal-02-后端设计.md` 第九章曾规划 `run / export / import / install-service / uninstall-service / service` 等命令，其中服务注册相关命令至今未实现。本次在保留既有 `start / status / version` 的基础上，按业务对象补齐分组子命令，并补齐 Windows 系统服务能力。

CLI 只作为后端 API 的客户端，不在 CLI 内直接读写 SQLite，也不复制校验、事务和依赖重映射逻辑。

## 2. 目标

1. 提供 `client / op / workflow / job / runs` 五组子命令，覆盖列表、详情、执行、导入导出和运行控制。
2. 所有资源操作通过现有 HTTP API 完成。
3. 所有分组命令支持按名称、ID 或列表序号定位实体；Run 按 runId 或列表序号定位；序号来自上一次 `list` 落盘的快照文件。
4. 列表默认输出精简表格，详情默认输出 JSON，并支持 `--format json|yaml`；所有列表带序号列。
5. 补齐 Windows 系统服务的安装、卸载和服务态入口。
6. 增加 `daemon.json` 实例发现、单实例校验和优雅退出，使用户无需手工拼接后端地址。
7. 保持现有 `start / status / version` 可用，不改变既有接口契约和数据库结构。
8. 在项目 `skills/ai-automation-cli/` 提供 CLI 使用 Skill，指导调用方优先使用 PATH 中的 `ai-automation.exe`，缺失时使用 release 脚本定义的部署绝对路径。

## 3. 术语与口径

| 术语 | 口径 |
| --- | --- |
| 实体 | Client、OP、Workflow、Job 四类可管理资源 |
| 名称 | 实体业务名称，全局唯一；CLI 优先按名称精确匹配 |
| ID | 后端生成的实体标识；名称未命中时按 ID 精确匹配 |
| 序号 | 上一次对应资源 `list` 落盘快照中的位置，从 1 开始；只在该快照的筛选结果内有效 |
| 列表快照 | `list` 成功后在 `<runDir>/.cli-temp/<kind>-list.json` 保存的筛选结果索引文件 |
| 普通终止 | 调用 `POST /api/runs/{runId}/terminate`，`force=false` |
| 强制终止 | 同一接口传 `force=true`，杀死在跑 OP 进程树并立即收敛 |
| 整条重跑 | 调用 `POST /api/runs/{runId}/rerun`，按原定义重新创建一条 Run |
| 等待终态 | CLI 轮询 `GET /api/runs/{runId}/status`，直到 Run 进入终态 |

## 4. 范围

### 4.1 纳入范围

- `client`：列表、详情、导入、导出。
- `op`：列表、详情、执行、导入、导出。
- `workflow`：列表、详情、执行、导入、导出。
- `job`：列表、详情、执行、启用、停用、导入、导出。
- `runs`：运行历史列表、Workflow/OP 运行详情、Node 执行记录、整条重跑、终止、强制终止、导出。
- `install-service`、`uninstall-service`、`service` 三个 Windows 服务命令。
- `daemon.json` 实例发现、单实例校验、Ctrl+C / SIGTERM / SCM 停止时的优雅退出。
- CLI 参数解析、HTTP 调用、输出格式、错误码映射及对应自动化测试。
- 项目内 `skills/ai-automation-cli/SKILL.md`：CLI 使用说明、可执行文件解析规则和典型调用示例。
- 需求文档、`docs/SUMMARY.md` 索引同步。

### 4.2 不纳入范围

- 不新增 Client / OP / Workflow / Job 的创建、修改、删除命令。
- 不提供从失败步骤重试，只提供整条 Run 重跑。
- 不保留通用 `run / export / import` 入口，统一改为分组命令。
- 不实现 Linux systemd 服务；本次服务命令仅支持 Windows。
- 不修改前端页面布局和交互。
- 不新增数据库表、字段或迁移。
- 不新增后端业务接口；只使用现有 HTTP API。
- 不实现 `start --open` 等原规划中的非命令型选项。
- 不实现跨机器远程文件下载；`runs export` 的文件由后端写出。

## 5. 现状与目标差异

| 场景 | 现状 | 本次目标 |
| --- | --- | --- |
| Client 查询 | 只能打开页面或手工调接口 | `client list / get` |
| Client 导入导出 | 只能页面操作或手工调接口 | `client import / export` |
| OP 执行 | 只能页面操作或手工调接口 | `op run`，支持入参、Client、工作区、等待 |
| Workflow 执行 | 只能页面操作或手工调接口 | `workflow run` |
| Job 启停 | 只能页面操作或手工调接口 | `job enable / disable` |
| 运行历史 | 只能页面查看 | `runs list / get`，支持序号和 Node 明细 |
| 运行控制 | 只能页面操作 | `runs rerun / terminate` |
| 运行历史导出 | 只能页面操作 | `runs export` 生成 XLSX |
| 实例定位 | `status/version` 手工传 `--base-url` | `daemon.json` 自动发现，`--base-url` 覆盖 |
| 系统服务 | 未实现 | `install-service / uninstall-service / service` |
| CLI 使用说明 | 无统一入口 | 项目 Skill `ai-automation-cli` 描述命令用法与可执行文件解析 |

## 6. 功能需求

### 6.1 命令树

```text
ai-automation
├─ start
├─ status
├─ version
├─ install-service
├─ uninstall-service
├─ service
├─ client
│  ├─ list
│  ├─ get <名称|ID|序号>
│  ├─ import <YAML 文件>
│  └─ export <名称|ID|序号> --output <完整文件路径> [--force]
├─ op
│  ├─ list
│  ├─ get <名称|ID|序号>
│  ├─ run <名称|ID|序号> --client <名称|ID|序号> [--inputs <JSON>|--inputs-file <文件>] [--workspace <目录>] [--wait]
│  ├─ import <YAML 文件>
│  └─ export <名称|ID|序号> --output <完整文件路径> [--force]
├─ workflow
│  ├─ list
│  ├─ get <名称|ID|序号>
│  ├─ run <名称|ID|序号> [--inputs <JSON>|--inputs-file <文件>] [--workspace <目录>] [--wait]
│  ├─ import <ZIP 文件>
│  └─ export <名称|ID|序号> --output <完整文件路径> [--force]
├─ job
│  ├─ list
│  ├─ get <名称|ID|序号>
│  ├─ run <名称|ID|序号> [--wait]
│  ├─ enable <名称|ID|序号>
│  ├─ disable <名称|ID|序号>
│  ├─ import <ZIP 文件>
│  └─ export <名称|ID|序号> --output <完整文件路径> [--force]
└─ runs
   ├─ list [筛选参数] [--page N] [--page-size N] [--all]
   ├─ get <runId|序号> [--node <stepId>]
   ├─ rerun <runId|序号> [--wait]
   ├─ terminate <runId|序号> [--force] [--yes]
   └─ export --output <完整 XLSX 路径> [筛选参数] [--force]
```

### 6.2 全局参数与连接

全局参数：

| 参数 | 说明 |
| --- | --- |
| `-c, --run-dir <目录>` | 运行目录，用于读取 `daemon.json`；`start` 也用它确定运行目录 |
| `--base-url <URL>` | 显式指定后端地址，优先级最高 |
| `--host <地址>` | `start / service / install-service` 使用，默认 `127.0.0.1` |
| `--port <端口>` | `start / service / install-service` 使用，默认 `7878` |
| `--static <目录>` | `start` 使用的静态资源目录，保持现状 |

连接规则：

1. 显式 `--base-url` 优先。
2. 未指定时读取 `-c` 运行目录下的 `daemon.json`，使用其中的 `host` 和 `port`。
3. `daemon.json` 中 `host=0.0.0.0` 时，CLI 使用 `127.0.0.1` 连接。
4. `status / version` 未发现运行实例时，保留 `http://127.0.0.1:7878` 兜底。
5. 其余命令未发现可用实例时，退出码 `3`，提示先执行 `start` 或传 `--base-url`。
6. `--base-url` 和 `daemon.json` 都不改变后端 API 的路径和请求体。

### 6.3 通用解析与输出

#### 6.3.1 实体与 Run 解析

实体（Client / OP / Workflow / Job）的资源引用参数统一为 `<名称|ID|序号>`；Run 的资源引用参数为 `<runId|序号>`，不按名称解析：

- 纯数字且长度小于 32：按上一次对应 `list` 快照的序号解析。
- 非纯数字，或长度为 32：按名称精确匹配；未命中再按 ID 精确匹配。
- 序号从 `1` 开始；`0`、越界、快照缺失、快照损坏分别报错。
- 名称匹配必须精确，不使用 LIKE 模糊结果直接定位。
- 无命中退出码 `7`；快照缺失退出码 `2`；快照损坏退出码 `1`。
- 名称本身是纯数字时无法用名称定位，必须改用 ID。
- Run 只接受 32 位十六进制 runId 或序号；传名称退出码 `2`。
- 序号只读快照，不回退实时列表；快照中的 `baseUrl` 与当前连接地址不一致时退出码 `8`。

#### 6.3.2 列表快照

每个资源一个快照文件，存放在 `-c` 运行目录下：

```text
<runDir>/.cli-temp/client-list.json
<runDir>/.cli-temp/op-list.json
<runDir>/.cli-temp/workflow-list.json
<runDir>/.cli-temp/job-list.json
<runDir>/.cli-temp/runs-list.json
```

- 快照保存“本次 `list` 筛选后的完整结果”，不是当前页。
- 序号在筛选结果内从 `1` 连续编号，翻页不改变序号。
- `list` 在锁内完成“拉取列表 → 筛选 → 写快照 → 生成输出”，保证终端显示与快照一致。
- 快照只保存 ID、名称和列表摘要，不保存 Run 的完整 `steps` 与输出正文。
- 快照带 `schemaVersion`、`kind`、`baseUrl`、`createdAtMs`、`filters`、`total`、`items`。
- 快照写入采用临时文件 + 原子替换；写失败退出码 `1`，不输出列表。

#### 6.3.3 输出

- 列表默认输出精简表格。
- 详情默认输出格式化 JSON。
- 查询命令支持 `--format json|yaml`，用于覆盖默认格式。
- 执行、启停、导入、重跑、终止等动作默认输出结果 JSON。
- `status / version` 保持现有 JSON 输出，不纳入列表/详情格式规则。
- 表格内容不截断名称和 runId，保证可直接复制。
- `--format json|yaml` 的列表项包含 `index`，值与表格序号列一致。

列表列：

| 命令 | 列 |
| --- | --- |
| `client list` | 序号、名称、类型、描述 |
| `op list` | 序号、名称、版本、类型、描述 |
| `workflow list` | 序号、名称、版本、节点数、需更新、描述 |
| `job list` | 序号、名称、版本、类型、启用、目标、描述 |
| `runs list` | 序号、runId、名称、目标类型、状态、触发方式、开始时间、耗时 |

#### 6.3.4 列表筛选与分页

- `client / op / workflow / job list` 支持 `--keyword <文本>`，按名称和描述做不区分大小写的包含匹配。
- `runs list` 支持 `--status`、`--triggered-by`、`--target-kind`、`--job-kind`、`--time-range`、`--workspace`、`--version`、`--keyword`。
- `runs list` 默认第 1 页、每页 20 条；支持 `--page`、`--page-size`、`--all`。
- 其他列表默认输出全部匹配项。
- 筛选和分页在 CLI 侧完成，因为现有列表接口一次返回全部数据。
- 快照保存筛选后的完整结果；序号是筛选结果内的位置，不是筛选前的全局排名。
- 分页只影响终端/JSON 展示，不影响快照和序号。

### 6.4 Client 命令

#### 6.4.1 `client list`

- 调用 `GET /api/clients`。
- 输出序号、名称、类型、描述。
- 支持 `--keyword` 和 `--format json|yaml`。

#### 6.4.2 `client get <名称|ID|序号>`

- 按名称、ID 或上一次 `client list` 快照序号定位 Client。
- 调用 `GET /api/clients/{id}`。
- 默认输出完整 Client JSON，包含环境变量等字段。
- 支持 `--format yaml`。

#### 6.4.3 `client import <YAML 文件>`

- 读取本机 UTF-8 YAML 文件。
- 调用 `POST /api/clients/import`，请求体为 `{ "yaml": "<文件内容>" }`。
- 校验、同名冲突和事务由后端负责。
- 成功输出后端返回结果；失败按错误码映射退出码。

#### 6.4.4 `client export <名称|ID|序号> --output <完整文件路径>`

- 调用 `POST /api/clients/{id}/export`，请求体为空对象，获取 `{ "yaml": "..." }`。
- 将 YAML 写入 `--output` 指定的完整路径。
- 父目录不存在时自动创建。
- 目标文件已存在时默认拒绝，传 `--force` 才覆盖。

### 6.5 OP 命令

#### 6.5.1 `op list`

- 调用 `GET /api/ops`。
- 输出序号、名称、版本、类型、描述。
- 支持 `--keyword` 和 `--format`。

#### 6.5.2 `op get <名称|ID|序号>`

- 调用 `GET /api/ops/{id}`。
- 默认输出完整 OP JSON。
- 支持 `--format yaml`。

#### 6.5.3 `op run <名称|ID|序号>`

- 必须传 `--client <名称|ID|序号>`，按 Client 名称、ID 或上一次 `client list` 快照序号解析为 `clientId`。
- Client 为纯数字时按 `client-list.json` 的序号解析；没有快照时退出码 `2`，提示先执行 `client list`。
- `--inputs <JSON>` 与 `--inputs-file <文件>` 互斥；都不传时使用 `{}`。
- `--inputs-file` 读取 JSON 对象，不允许数组或标量。
- `--workspace <目录>` 可选，未传时由后端按 OP 定义解析。
- 调用 `POST /api/ops/{id}/execute`，请求体包含 `clientId`、`inputs`、可选 `workspace`。
- 默认投递后立即输出 `runId`。
- `--wait` 时轮询到终态，输出最终 Run 详情；失败/超时/取消退出码 `4`。

#### 6.5.4 `op import <YAML 文件>`

- 读取本机 YAML 文件。
- 调用 `POST /api/ops/import`，请求体为 `{ "yaml": "<文件内容>" }`。
- 成功输出后端返回结果。

#### 6.5.5 `op export <名称|ID|序号> --output <完整文件路径>`

- 调用 `POST /api/ops/{id}/export`，获取 `{ "yaml": "..." }`。
- 写入指定文件。
- 已存在时默认拒绝，`--force` 覆盖。

### 6.6 Workflow 命令

#### 6.6.1 `workflow list`

- 调用 `GET /api/workflows`。
- 输出序号、名称、版本、节点数、需更新、描述。
- 支持 `--keyword` 和 `--format`。

#### 6.6.2 `workflow get <名称|ID|序号>`

- 调用 `GET /api/workflows/{id}`。
- 默认输出完整 Workflow JSON，包括节点定义。
- 支持 `--format yaml`。

#### 6.6.3 `workflow run <名称|ID|序号>`

- `--inputs` 与 `--inputs-file` 互斥，默认 `{}`。
- `--workspace <目录>` 可选。
- 调用 `POST /api/workflows/{id}/execute`。
- 默认输出 `runId`；`--wait` 时等待终态并输出最终 Run 详情。
- `needsUpdate`、节点未绑定 Client、缺少必填入参等错误由后端返回。

#### 6.6.4 `workflow import <ZIP 文件>`

- 读取本机 ZIP 二进制。
- Base64 编码后调用 `POST /api/workflows/import`，请求体为 `{ "zip": "<base64>" }`。
- ZIP 内部结构、依赖重映射和冲突由后端校验。

#### 6.6.5 `workflow export <名称|ID|序号> --output <完整文件路径>`

- 调用 `POST /api/workflows/{id}/export`，获取 `{ "zip": "<base64>" }`。
- 解码后写入指定 ZIP 文件。
- 已存在时默认拒绝，`--force` 覆盖。

### 6.7 Job 命令

#### 6.7.1 `job list`

- 调用 `GET /api/jobs`。
- 输出序号、名称、版本、类型、启用状态、目标、描述。
- 支持 `--keyword` 和 `--format`。

#### 6.7.2 `job get <名称|ID|序号>`

- 调用 `GET /api/jobs/{id}`。
- 默认输出完整 Job JSON。
- 支持 `--format yaml`。

#### 6.7.3 `job run <名称|ID|序号>`

- 调用 `POST /api/jobs/{id}/run`。
- 默认输出 `runId`。
- `--wait` 时等待终态，失败/超时/取消退出码 `4`。
- Job 的 `needsUpdate`、并发策略、全局 waiting 上限由后端校验。

#### 6.7.4 `job enable / disable <名称|ID|序号>`

- 分别调用 `POST /api/jobs/{id}/enable` 和 `POST /api/jobs/{id}/disable`。
- 输出更新后的 Job JSON。
- 不存在退出码 `7`。

#### 6.7.5 `job import <ZIP 文件>`

- 读取 ZIP 二进制，Base64 编码。
- 调用 `POST /api/jobs/import`，请求体为 `{ "zip": "<base64>" }`。

#### 6.7.6 `job export <名称|ID|序号> --output <完整文件路径>`

- 调用 `POST /api/jobs/{id}/export`，获取 `{ "zip": "<base64>" }`。
- 解码后写入指定 ZIP 文件。
- 已存在时默认拒绝，`--force` 覆盖。

### 6.8 Runs 命令

#### 6.8.1 `runs list`

- 调用 `GET /api/runs`，由 CLI 在本地完成筛选、排序和分页。
- 默认按开始时间倒序，最新在前。
- 默认第 1 页、每页 20 条；`--all` 输出全部。
- 每行显示快照序号 `#`、runId、名称、目标类型、状态、触发方式、开始时间、耗时。
- 支持的筛选参数与后端导出接口一致：
  - `--status waiting|running|terminating|success|failed|cancelled|timeout`
  - `--triggered-by manual|schedule|single_op|single_workflow|retry`
  - `--target-kind op|workflow`
  - `--job-kind persistent|virtual`
  - `--time-range last_1h|last_24h|last_2d|last_3d|last_5d|last_30d`
  - `--workspace <路径>`
  - `--version <Job 版本号>`
  - `--keyword <文本>`
- 筛选后的完整结果写入 `runs-list.json`；序号在该结果内从 1 开始，分页不改变序号。
- 支持 `--format json|yaml`，输出当前页；传 `--all` 时输出全部匹配项。

#### 6.8.2 `runs get <runId|序号>`

- 必须传 runId 或列表序号，不默认展示最新。
- 纯数字且长度小于 32 视为快照序号；32 位十六进制视为 runId。
- 序号按上一次 `runs list` 的筛选结果计算，1 表示该结果中最新一条；快照缺失退出码 `2`。
- 序号越界退出码 `7`，并输出快照中的 Run 总数。
- 快照 `baseUrl` 与当前连接地址不一致时退出码 `8`，提示重新 `runs list`。
- 调用 `GET /api/runs/{runId}`，默认输出完整 Run JSON。
- Workflow Run 的 `steps` 即各 Node 摘要，至少包含 OP 名称、状态、开始/结束时间、退出码。
- OP Run 的 `steps` 为单个 OP 步骤。
- 支持 `--format yaml`。

#### 6.8.3 `runs get <runId|序号> --node <stepId>`

- 先按 runId 或序号定位 Run。
- `--node` 只接受 `stepId`，不使用快照序号。
- 在 `steps` 中按 `stepId` 精确查找 Node；不存在退出码 `7`。
- 调用 `GET /api/runs/{runId}/steps/{stepId}` 获取该 Node 的执行记录。
- 输出结构包含 `runId`、`step` 摘要和 `records` 数组，记录按 `activationSeq`、`retrySeq` 倒序。
- 用于查看单个 Workflow Node 对应的 OP 执行明细。

#### 6.8.4 `runs rerun <runId|序号>`

- 调用 `POST /api/runs/{runId}/rerun`，整条重跑。
- 不提供从失败步骤重试。
- 默认输出新 `runId`。
- `--wait` 时轮询新 Run 到终态，输出最终详情；失败/超时/取消退出码 `4`。
- Run 未结束、目标已删除、并发上限等错误由后端返回。

#### 6.8.5 `runs terminate <runId|序号>`

- 普通终止调用 `POST /api/runs/{runId}/terminate`，请求体 `{ "force": false }`。
- 交互终端要求输入一次 `YES` 确认。
- `--yes` 跳过普通终止确认，供脚本使用。
- `--force` 调用同一接口并传 `{ "force": true }`，直接强制终止，不再确认。
- 同时传 `--force` 和 `--yes` 时，按强制终止执行。
- 输出终止请求结果；终态、不可终止、强制终止进行中等错误按后端返回码映射。

#### 6.8.6 `runs export --output <完整 XLSX 路径>`

- 复用 `runs list` 的全部筛选参数。
- `--output` 必须是完整 `.xlsx` 文件路径。
- 将路径拆为目录和文件名，调用 `POST /api/runs/export`，请求体包含 `filters`、`filePath`、`fileName`。
- 输出后端返回的 `filePath`、`count`、`detailCount`。
- 后端负责生成 XLSX 并写文件；CLI 不自行拼装表格。
- 使用 `--base-url` 连接远程实例时，文件落在后端机器，CLI 必须明确提示路径归属。
- 本地目标文件已存在时默认拒绝，`--force` 后继续调用后端。

### 6.9 导入导出通用规则

- `--output` 必须传完整文件路径，不自动命名。
- 父目录不存在时自动创建。
- 目标文件已存在时默认拒绝，必须传 `--force` 才能覆盖。
- 导入文件必须存在且可读；读取失败退出码 `1`。
- Client/OP 导入文件按 UTF-8 YAML 读取。
- Workflow/Job 导入文件按 ZIP 二进制读取并 Base64 编码。
- 后端 400/409 映射退出码 `8`；404 映射退出码 `7`；5xx 映射退出码 `1`。
- 导入成功后输出后端返回的实体信息；导出成功后输出写入的绝对路径。

### 6.10 Windows 系统服务

命令：

```text
ai-automation install-service [-c <绝对运行目录>] [--name <服务名>] [--host <地址>] [--port <端口>]
ai-automation uninstall-service [--name <服务名>]
ai-automation service [-c <绝对运行目录>] [--name <服务名>] [--host <地址>] [--port <端口>]
```

规则：

1. 三个命令仅 Windows 可用；其他平台输出“不支持”并退出码 `6`。
2. `install-service` 和 `uninstall-service` 需要管理员权限；非管理员退出码 `6`，提示以管理员身份运行。
3. 服务名默认 `ai-automation`，显示名 `AI Automation`；服务名只允许字母、数字、下划线、连字符。
4. `install-service` 未传 `-c` 时使用 `C:\ProgramData\ai-automation`；显式传入必须是绝对路径。
5. `ImagePath` 写入带引号的 exe 绝对路径、`service` 子命令、`--name <服务名>`、运行目录、host、port。
6. 服务登录账户为 `LocalSystem`，启动类型为自动，失败恢复策略为重新启动。
7. 服务已存在时 `install-service` 报错并提示先卸载，不静默覆盖。
8. `uninstall-service` 先停止服务再删除注册；不删除运行目录、配置、数据库和日志。
9. `service` 为 SCM 入口，一般不手工执行；未传 `-c` 时使用 `C:\ProgramData\ai-automation`；未传 `--name` 时使用默认服务名；stdout/stderr 丢弃，日志写运行目录，启动/停止/致命错误写 Windows 事件日志。
10. 收到 `SERVICE_CONTROL_STOP` 或 `SHUTDOWN` 时先报 `StopPending`，复用优雅退出，完成后报 `Stopped`。
11. 服务运行期间，同一运行目录的手工 `start` 必须被单实例校验拒绝。

### 6.11 启动、实例发现与优雅退出

#### 6.11.1 `daemon.json`

- `start` 绑定端口成功后写入 `{pid, host, port, startedAtMs, version}`。
- 写入位置为 `-c` 运行目录下的 `daemon.json`。
- `host` 使用可连接地址：监听 `0.0.0.0` 时写 `127.0.0.1`。
- 正常退出时删除该文件。
- 文件缺失、损坏、PID 不存在、PID 不是 `ai-automation` 或 `daemon.lock` 未被占用时，CLI 视为陈旧实例，允许覆盖。

#### 6.11.2 单实例校验

- `start` 启动前先以非阻塞方式获取同运行目录的 `daemon.lock`；获取失败退出码 `5`。
- 获取锁后再读取 `daemon.json`；仅当文件存在、PID 存活且进程映像确认为 `ai-automation` 时，判定已有实例。
- 已有实例时释放锁并退出码 `5`，不启动第二个 daemon。
- 端口被占用时释放锁并退出码 `5`，提示改用 `--port`。
- `daemon.lock` 由 daemon 进程持有到退出，进程崩溃后由操作系统自动释放。

#### 6.11.3 优雅退出

- `start` 支持 Ctrl+C / SIGTERM。
- 服务模式支持 SCM 停止和关机事件。
- 退出流程：停止接收新任务 → 等待在途 Run 收敛 → 关闭 HTTP 与调度器。
- 等待上限 30 秒；超时记 WARN 并退出，未收敛 Run 由下次启动恢复逻辑接管。
- 退出时删除 `daemon.json`。

#### 6.11.4 兼容性

- 移除 `start` 现有的 `run` 别名，避免与分组命令语义冲突。
- `status / version` 的命令名、参数和输出保持不变；`--base-url` 提升为全局参数后仍可放在子命令后。
- 无参数执行二进制仍等价于 `start`。

### 6.12 错误与退出码

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 通用失败：配置、IO、JSON/YAML 解析、5xx、快照损坏 |
| 2 | 用法错误：未知子命令、参数冲突、缺少必填参数、缺少列表快照 |
| 3 | 未发现可连接的 daemon |
| 4 | `--wait` 的 Run 终态为 failed / timeout / cancelled |
| 5 | 启动失败：运行目录不可用、端口占用、已有实例 |
| 6 | 服务操作失败：非 Windows、非管理员、SCM 错误 |
| 7 | 目标不存在：实体、Run、Node、序号越界 |
| 8 | 校验或冲突：后端 400/409、名称冲突、参数非法、快照被占用、快照实例不匹配 |

错误输出统一为：

```text
错误 [CODE]: message
```

后端返回 `{ "error": { "code": "...", "message": "..." } }` 时，CLI 必须解析并保留错误码；不得只输出 HTTP 状态码。

### 6.13 列表快照与并发锁

- 每个资源一个快照文件和一个 `.lock` 文件；路径为 `<runDir>/.cli-temp/`。
- 锁为操作系统文件锁，不使用“锁文件存在即占用”的 PID 方案；进程退出由 OS 自动释放。
- 同一资源的 `list` 和序号解析互斥；不同资源可并行。
- 获取锁失败每 100ms 重试，最多 5 秒；超时退出码 `8`。
- `list` 在锁内完成拉取、筛选、写快照和生成输出；输出生成后释放锁再打印。
- 序号解析只在锁内读快照，拿到 ID 后释放锁；后端调用不持锁。
- 快照原子替换：Unix 使用 `rename`；Windows 使用 `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`。
- 快照缺失退出码 `2`；快照无法解析退出码 `1`；`baseUrl` 不一致退出码 `8`；序号越界退出码 `7`。
- 纯数字实体名称与序号冲突时，必须使用 ID。

### 6.14 项目 Skill：`ai-automation-cli`

交付路径：`skills/ai-automation-cli/SKILL.md`。

Skill 内容要求：

1. 以本提案的命令树为准，说明 `client / op / workflow / job / runs` 五组命令及 `start / status / version / install-service / uninstall-service / service`。
2. 说明全局参数 `-c/--run-dir`、`--base-url`、`--host`、`--port`、`--static` 的用途和连接优先级。
3. 说明序号来自上一次对应 `list` 的快照，必须先 `list` 再使用序号；快照筛选、分页、`baseUrl` 和锁冲突规则与 CLI 一致。
4. 说明列表表格、详情 JSON、`--format json|yaml`、执行默认返回 `runId`、`--wait` 等待终态。
5. 说明导入导出必须使用完整文件路径，默认拒绝覆盖，显式 `--force` 才覆盖。
6. 说明 `runs get --node` 用于 Node 详情，`runs terminate` 普通终止与 `--force` 强制终止的差异。
7. 说明 Windows 服务命令仅 Windows 可用；非 Windows 退出码 `6`。
8. 提供可复制的 PowerShell 调用片段和常用命令示例。

可执行文件解析规则：

1. 优先使用 PATH 中的 `ai-automation.exe`。
2. PATH 中不存在时，使用 `.build/release.ps1` 定义的部署绝对路径 `C:\develop\ai-automation\ai-automation.exe`。
3. 上述绝对路径指 release 脚本的 `$DstExe` 部署路径；`D:\cargo_target\release` 构建产物不作为 Skill 回退路径。
4. 两者都不存在时停止执行并明确报错；不回退到 debug 产物、其他目录或直接 HTTP 调用。
5. Skill 只描述如何调用 CLI，不复制 CLI 业务逻辑，不直接访问数据库或后端 API。

## 7. 非功能需求

1. CLI 不直接打开 SQLite，不引用 `repo` 层，不复制后端业务校验。
2. 所有网络请求统一走一个 HTTP 客户端封装，支持 GET/POST、JSON 请求体、错误解析和超时。
3. 输出表格不换行、不截断名称和 runId；需要机器读取时使用 `--format json|yaml`。
4. 命令帮助文本必须包含每个子命令的用途、必填参数和一个示例。
5. 密码、Token、环境变量值不在日志中输出。
6. 新增代码遵循项目现有 Rust 风格，单函数不超过 120 行。
7. 不改变现有 API 路径、请求体和响应结构。
8. 新增测试不依赖真实 daemon 端口；HTTP 层使用可注入的 base URL 或测试服务器。
9. 快照写入必须原子替换；同一资源读写由 OS 文件锁串行化，锁等待上限 5 秒。
10. Windows 服务安装、卸载、SCM 入口使用 `windows-service` crate；事件日志使用 `windows-sys`。

## 8. 验收标准

1. `ai-automation --help` 可见 `client / op / workflow / job / runs / install-service / uninstall-service / service`。
2. `client list/get/import/export` 全部可用；详情包含完整字段；导出文件内容可被重新导入。
3. `op list/get/run/import/export` 全部可用；`op run` 未传 `--client` 时给出明确用法错误。
4. `workflow list/get/run/import/export` 全部可用；`workflow run` 支持入参和等待。
5. `job list/get/run/enable/disable/import/export` 全部可用；启停后状态立即反映在详情中。
6. 五组 `list` 均输出序号列；`runs list` 支持全部筛选参数、分页和 `--all`。
7. 任一分组命令执行 `list` 后，对应 `<kind>-list.json` 落盘；同一资源并发 `list` 串行执行，锁超时退出码 `8`。
8. `client get/export`、`op get/run/export`、`workflow get/run/export`、`job get/run/enable/disable/export`、`runs get/rerun/terminate` 均可用序号定位。
9. `runs get <runId>` 能展示 Workflow 节点列表；`runs get <runId> --node <stepId>` 能展示该 Node 的执行记录。
10. `runs get <序号>` 按上一次 `runs list` 的筛选结果定位；翻页不改变序号，越界返回退出码 `7`。
11. 快照缺失返回退出码 `2`；快照损坏返回退出码 `1`；`baseUrl` 不一致返回退出码 `8`。
12. `runs rerun` 生成新 Run；不提供失败步骤重试入口。
13. `runs terminate` 普通终止要求输入 `YES`；`--yes` 跳过；`--force` 直接强制终止且不询问。
14. `runs export` 生成 XLSX，筛选条件与 `runs list` 一致，输出后端返回的实际路径。
15. `daemon.json` 自动发现生效；删除该文件后，非 `status/version` 命令返回退出码 `3`。
16. 同一运行目录重复 `start` 被拒绝，退出码 `5`。
17. Windows 服务可安装、启动、停止、卸载；卸载后运行目录和数据保留。
18. 现有 Rust 与 UI 测试全部通过；新增 CLI 参数解析、序号解析、快照锁、输出格式、错误码映射测试通过。
19. 代码中不存在 CLI 直接访问 SQLite 或 `repo` 层的路径。
20. `skills/ai-automation-cli/SKILL.md` 存在，覆盖全部命令组、序号/快照、输出、执行、导入导出、运行控制和 Windows 服务说明。
21. Skill 优先调用 PATH 中的 `ai-automation.exe`；PATH 缺失时调用 `C:\develop\ai-automation\ai-automation.exe`；两者都不存在时明确报错，不静默改用其他路径。

## 9. 风险与约束

| 风险 | 影响 | 应对 |
| --- | --- | --- |
| Windows 服务注册依赖管理员权限 | 自动化测试无法覆盖真实安装/卸载 | 参数与错误路径自动化测试，安装/卸载在本机手工验收 |
| `runs export` 由后端写文件 | 远程 `--base-url` 时文件不在 CLI 本机 | 输出明确提示路径归属；后续如需远程下载另开需求 |
| `daemon.json` PID 复用 | 可能误判实例存活 | 校验 PID 对应进程身份，不只看 PID 是否存在 |
| 移除 `start` 的 `run` 别名 | 旧脚本使用 `ai-automation run` 会失效 | 在帮助和文档中注明迁移到 `job run` |
| Linux 服务未覆盖 | Linux 部署无法用系统服务托管 | 本次明确仅 Windows，Linux systemd 记为遗留事务 |
| 列表接口一次返回全量数据 | 运行历史很大时 CLI 内存和输出压力 | `runs list` 本地分页，默认 20 条；必要时先筛选 |
| 导入导出覆盖已有文件 | 误覆盖用户文件 | 默认拒绝，必须显式 `--force` |
| 快照与实际列表存在时间差 | 序号可能指向已删除或已变化的对象 | 消费时后端返回 404 映射 `7`；提示重新 `list` |
| 纯数字实体名称与序号冲突 | 无法按名称定位 | 文档明确要求改用 ID |
| 同一资源并发 `list` | 快照互相覆盖 | OS 文件锁串行化；5 秒超时退出码 `8` |
| 快照锁被异常进程长期占用 | 列表和序号解析不可用 | OS 锁随进程退出释放；超时提示检查占用进程 |
| PATH 中存在旧版 `ai-automation.exe` | Skill 优先 PATH 可能调用旧版本 | Skill 调用前先执行 `version`；版本不符时提示，由调用方确认后改用 release 绝对路径 |
| 部署绝对路径不存在 | Skill 无法调用 CLI | 明确报错并提示先执行 `.build/release.ps1`；不回退 debug 或直接 HTTP |

### 9.1 已确认口径

- 范围包含原列功能、Job 启停、原规划中缺失的服务命令。
- 不保留通用 `run / export / import`，只保留分组命令。
- 不做失败步骤重试，只做整条 Run 重跑。
- 执行和重跑默认不等待，显式 `--wait` 才等待终态。
- 普通终止确认一次，`--force` 直接强制终止、不再确认。
- 服务命令仅支持 Windows。
- 导入导出必须指定完整文件路径。
- 序号覆盖全部分组命令；序号来自上一次对应 `list` 落盘的快照，不做实时列表反查。
- 每个资源一个快照文件和一把锁；同一资源串行，不同资源可并行；锁等待上限 5 秒。
- 快照保存筛选后的完整结果，序号只在筛选结果内有效，翻页不改变序号。
- 快照 `baseUrl` 与当前连接地址不一致时拒绝使用。
- 纯数字实体名称与序号冲突时，必须使用 ID。
- 项目内提供 `skills/ai-automation-cli/SKILL.md`，优先调用 PATH 中的 `ai-automation.exe`，缺失时调用 release 脚本定义的绝对路径。
- Linux 平台（systemd 服务、Linux 快照锁验收）记为遗留事务。

### 9.2 待确认项

无。上述口径已确认，可进入设计阶段。

## 10. 交付物

- `proposal.md`：本需求提案。
- 设计阶段输出 `design.md`、`use-case.md`、`test-case.md`。
- 任务规划阶段输出 `tasks.md`。
- 代码交付：CLI 子命令、HTTP 客户端封装、列表快照与文件锁、`daemon.json`、Windows 服务接入及测试。
- Skill 交付：`skills/ai-automation-cli/SKILL.md`，说明 CLI 用法、可执行文件解析和常用示例。
- `docs/SUMMARY.md` 索引新增本需求目录。

## 补充（2026-12-10）

### 1. 背景与问题

`runs get --node` 已能查询 Node 的数据库执行记录，但当前实现固定调用 `GET /api/runs/{runId}/steps/{stepId}`，只返回 `step_records` 快照。运行中的 Node 尚未写最终 `rawOutput`，CLI 因此看不到正在产生的 stdout/stderr。

这与 `20261208-1101_运行历史界面增强` 已采用的实时结果契约不一致：运行中先查执行结果，步骤结束后改查 step 记录查询接口。

### 2. 补充范围

- 仅调整 `runs get <runId|序号> --node <stepId>` 的数据来源与输出。
- 复用现有 `GET /api/runs/{run_id}/steps/{step_id}/output`，不新增后端接口、数据库字段或前端页面改动。
- 本节替代 `6.8.3` 中“运行中仍直接调用数据库记录接口”的旧口径；`6.8.3` 原文保留作历史记录，冲突时以本节为准。
- 不新增 `--activation-seq` / `--retry-seq` 参数；默认定位该 `stepId` 下 `(activationSeq, retrySeq)` 最大的记录。
- 不提供 `--follow` 持续跟随；一次查询读取到当前 EOF 即返回。

### 3. 行为要求

1. 先按 runId 或序号定位 Run，并在 `steps` 中校验 `stepId` 存在；不存在退出码 `7`。
2. 调用 `GET /api/runs/{runId}/steps/{stepId}`（step 记录查询接口）取当前记录列表，并选取 `(activationSeq, retrySeq)` 最大的记录作为当前记录。
3. 当前记录为 `waiting` 或 `running` 时，请求实时结果接口 `GET /api/runs/{runId}/steps/{stepId}/output`，并显式传入该记录的 `activationSeq`、`retrySeq`，避免查询期间切换记录。
4. 实时结果接口返回 `200` 时，从 `stdoutOffset=0`、`stderrOffset=0` 开始读取；`hasMore=true` 时按返回的新 offset 继续读取，直到当前 EOF。
5. 实时结果接口返回 `404 OUTPUT_NOT_FOUND`，或返回的 `status` 已不在 `waiting/running` 时，重新调用 step 记录查询接口取最终结果。
6. 当前记录不是 `waiting/running` 时，直接使用第 2 步 step 记录查询接口返回的结果，不再请求实时结果接口。
7. CLI 全程通过 HTTP 接口查询，不直接读取 SQLite；`RUN_NOT_FOUND` / `STEP_NOT_FOUND` 保留后端错误码并退出 `7`；`400` 仍映射 `8`，`5xx` 仍映射 `1`。
8. 输出不暴露数据来源，不返回 `source`、`live` 等内部字段；统一按 Step 结果对象呈现。
9. `--format json|yaml` 对两种来源均生效。

### 4. 输出结构

统一结构：

```json
{
  "runId": "a1b2c3d4e5f60718293a4b5c6d7e8f90",
  "step": "node-3",
  "status": "running",
  "activationSeq": 1,
  "retrySeq": 1,
  "result": "已产生的 stdout 文本",
  "stderr": "",
  "hasMore": false,
  "records": []
}
```

步骤结束后：

```json
{
  "runId": "a1b2c3d4e5f60718293a4b5c6d7e8f90",
  "step": "node-3",
  "status": "success",
  "activationSeq": 1,
  "retrySeq": 1,
  "result": "完整输出",
  "stderr": null,
  "hasMore": false,
  "records": [
    {
      "activationSeq": 1,
      "retrySeq": 1,
      "status": "success",
      "rawOutput": "完整输出"
    }
  ]
}
```

- `status` 来自当前 StepRecord；`waiting/running` 表示尚未结束，其余为终态。
- `result` 是统一结果字段：运行中取实时 stdout，已结束取该记录 `rawOutput`。
- `stderr` 运行中取实时 stderr；已结束时数据库不单独保存 stderr，固定为 `null`，错误信息仍在 `records[].error`。
- `records` 始终存在：运行中为空数组；已结束为按 `activationSeq/retrySeq` 倒序的完整记录。
- `hasMore` 只表示本次实时读取是否因轮次上限被截断；步骤记录接口分支固定为 `false`。
- 不返回 `source`、`live`、`stdoutOffset/stderrOffset` 等读取实现字段。

### 5. 验收标准

1. 运行中的 OP Node 执行 `runs get <runId> --node <stepId>`，`status` 为 `waiting/running`，`result` 包含执行中已产生的文本，退出码 `0`。
2. 同一 Node 执行完成后再次查询，`status` 为终态，`result` 包含完整输出，`records[].rawOutput` 与 `result` 一致。
3. 查询与步骤结束并发时，收到 `OUTPUT_NOT_FOUND` 后能再调 step 记录查询接口并成功输出终态结果，不把 404 暴露给用户。
4. 输出中不存在 `source` / `live` 字段；用户只按 `status` 和 `result` 读取，不需要知道数据来自实时输出接口还是 step 记录查询接口。
5. 已完成 Node 的 `records` 字段保留，既有消费方可继续读取详细记录。
6. `stepId` 不存在仍退出 `7`；实时接口参数错误仍退出 `8`；服务端错误仍退出 `1`。
7. 不新增后端接口、数据库字段、前端页面改动；Rust 测试与 CLI 集成测试通过。

### 6. 本次不做

- 不做实时输出落库。
- 不做多记录批量合并输出。
- 不做长时间跟随或断线重连。
- 不改变 `runs get` 无 `--node` 的输出。
- 不改变终止、重跑、导出行为。

## 待确认（2026-12-10）

无。输出统一为 `status + result + records`，不暴露数据来源；`--node` 不新增序列参数；实时读取为一次查询到当前 EOF。
