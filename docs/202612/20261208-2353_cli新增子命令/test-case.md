# CLI 新增子命令 —— 集成测试用例

## 1. 测试范围

覆盖：

- clap 命令树、全局参数、互斥参数、默认值。
- HTTP 客户端、错误码映射、base URL 发现。
- 列表快照写入、筛选、分页、序号解析、原子替换。
- 资源文件锁串行、跨资源并行、5 秒超时。
- Client / OP / Workflow / Job / Runs 全部命令。
- 导入导出文件与覆盖策略。
- `daemon.json`、单实例、优雅退出。
- Windows 服务安装/卸载/SCM 停止。
- `skills/ai-automation-cli/SKILL.md` 的可执行文件解析、命令覆盖与序号前置。
- 既有 `status/version` 与 UI 回归。

不覆盖：

- Linux systemd 服务；记为遗留事务。
- 远程文件下载。
- 前端页面改动。

## 2. 公共前置与工具

### 2.1 环境

- Windows 10/11，PowerShell 7。
- Rust 工具链 1.89；Cargo 路径 `C:\develop\Rsut\cargo\bin\cargo.exe`。
- 编译产物目录 `D:\cargo_target`。
- 测试二进制：`D:\cargo_target\debug\ai-automation.exe`。
- 测试运行目录：`%TEMP%\ai-automation-cli-<pid>`，每个用例独立。
- 测试端口：`17878`，避免占用 7878。
- 测试 HTTP 服务：`127.0.0.1:0`，由 axum 启动，返回固定 JSON。
- Skill 目录：`F:\project\workflow\skills\ai-automation-cli`。
- 部署绝对路径：`C:\develop\ai-automation\ai-automation.exe`。

### 2.2 建议的测试辅助

```powershell
$exe = "D:\cargo_target\debug\ai-automation.exe"
$run = Join-Path $env:TEMP ("ai-automation-cli-" + $PID)
New-Item -ItemType Directory -Force -Path $run | Out-Null
```

- `Invoke-Cli`：执行命令，捕获 stdout/stderr/exit code。
- `Get-Snapshot`：读取 `<run>\.cli-temp\<kind>-list.json` 并 `ConvertFrom-Json`。
- `Start-TestDaemon`：`Start-Process $exe -ArgumentList "start","-c",$run,"--port","17878"`，轮询 `status`。
- `Stop-TestDaemon`：发送 Ctrl+C 或 `Stop-Process`，清理 `daemon.json`。
- `New-TestServer`：axum 路由返回固定 `{items,total,page,pageSize}` 或错误体。

### 2.3 判定原则

- 退出码必须与用例一致；不能只看输出文本。
- 成功命令的 stdout 必须是合法 JSON（动作/详情）或包含表头（列表）。
- 快照必须可解析，`total == items.len()`，`index` 连续。
- 失败命令不得留下半写快照；临时文件应被清理。
- 列表命令不得修改数据库；可用 `data.db` 的 mtime 或只读连接核对。
- 每个用例结束清理运行目录、端口、后台进程。

## 3. 用例清单

| 编号 | 名称 | 类型 | 优先级 |
| --- | --- | --- | --- |
| CLI-01 | `--help` 命令树完整 | CLI | P0 |
| CMD-01 | 参数互斥与默认值 | CLI | P0 |
| API-01 | CLI 不直接访问 SQLite | 静态 | P1 |
| SNAP-01 | `list` 写快照并输出序号 | 快照 | P0 |
| SNAP-02 | 筛选后快照保存完整结果 | 快照 | P0 |
| SNAP-03 | 分页不改变序号 | 快照 | P0 |
| SNAP-04 | 快照缺失退出码 2 | 快照 | P0 |
| SNAP-05 | 快照损坏退出码 1 | 快照 | P0 |
| SNAP-06 | baseUrl 不一致退出码 8 | 快照 | P0 |
| SNAP-07 | 原子写不留下半文件 | 快照 | P1 |
| LOCK-01 | 同资源串行 | 锁 | P0 |
| LOCK-02 | 不同资源并行 | 锁 | P1 |
| LOCK-03 | 5 秒锁超时退出码 8 | 锁 | P0 |
| RES-01 | 实体序号解析 | 解析 | P0 |
| RES-02 | 实体名称解析 | 解析 | P0 |
| RES-03 | 实体 ID 解析 | 解析 | P0 |
| RES-04 | 序号 0/越界退出码 7 | 解析 | P0 |
| RES-05 | 纯数字名称冲突 | 解析 | P1 |
| RES-06 | Run 序号/ID 解析 | 解析 | P0 |
| OUT-01 | 列表表格列完整 | 输出 | P0 |
| OUT-02 | JSON 列表包含 index | 输出 | P0 |
| OUT-03 | YAML 详情 | 输出 | P1 |
| OUT-04 | 时间/耗时格式化 | 输出 | P1 |
| RUN-01 | `op run` 立即返回 | 执行 | P0 |
| RUN-02 | `op run --wait` 成功 | 执行 | P0 |
| RUN-03 | `op run --wait` 失败退出码 4 | 执行 | P0 |
| RUN-04 | `workflow run` | 执行 | P0 |
| RUN-05 | Job 启停与执行 | 执行 | P0 |
| RUN-06 | `runs list` 全部筛选 | 查询 | P0 |
| RUN-07 | `runs get` 完整详情 | 查询 | P0 |
| RUN-08 | `runs get --node` | 查询 | P0 |
| RUN-09 | Node 不存在退出码 7 | 查询 | P0 |
| RUN-10 | 分页与 `--all` | 查询 | P1 |
| RUN-11 | 重跑 | 控制 | P0 |
| RUN-12 | 重跑 `--wait` | 控制 | P1 |
| RUN-13 | 普通终止 YES 确认 | 控制 | P0 |
| RUN-14 | `--yes` / `--force` | 控制 | P0 |
| RUN-15 | 非终端未 `--yes` 退出码 2 | 控制 | P1 |
| IO-01 | Client 导入导出往返 | 导入导出 | P0 |
| IO-02 | OP 导入导出往返 | 导入导出 | P0 |
| IO-03 | Workflow ZIP 往返 | 导入导出 | P0 |
| IO-04 | Job ZIP 往返 | 导入导出 | P1 |
| IO-05 | 目标已存在拒绝/`--force` | 导入导出 | P0 |
| IO-06 | 相对 `--output` 退出码 2 | 导入导出 | P1 |
| DAEMON-01 | 启动写 `daemon.json` | daemon | P0 |
| DAEMON-02 | `status` 自动发现 | daemon | P0 |
| DAEMON-03 | 无实例非 status 退出码 3 | daemon | P0 |
| DAEMON-04 | 重复启动退出码 5 | daemon | P0 |
| DAEMON-05 | 陈旧 PID 映像不误判 | daemon | P1 |
| DAEMON-06 | Ctrl+C 优雅退出 | daemon | P0 |
| DAEMON-07 | 在途 Run 等待上限 | daemon | P1 |
| DAEMON-08 | 退出删除 `daemon.json` | daemon | P1 |
| SVC-01 | 非 Windows 退出码 6 | 服务 | P0 |
| SVC-02 | 安装参数与 ServiceInfo | 服务 | P0 |
| SVC-03 | 服务已存在报错 | 服务 | P1 |
| SVC-04 | 卸载先停后删 | 服务 | P0 |
| SVC-05 | SCM Stop 优雅退出 | 服务 | P0 |
| SVC-06 | 事件日志 | 服务 | P2 |
| ERR-01 | 404 → 7 | 错误 | P0 |
| ERR-02 | 400/409 → 8 | 错误 | P0 |
| ERR-03 | 5xx → 1 | 错误 | P0 |
| ERR-04 | 连接失败 → 3 | 错误 | P0 |
| ERR-05 | `--wait` 超时 → 4 | 错误 | P1 |
| ERR-06 | 导出响应缺字段 → 1 | 错误 | P1 |
| ERR-07 | 保留后端错误码 | 错误 | P1 |
| ERR-08 | 远程导出路径提示 | 错误 | P2 |
| REG-01 | `status/version` 输出不变 | 回归 | P0 |
| REG-02 | 无参数等价 `start` | 回归 | P1 |
| REG-03 | `run` 别名移除 | 回归 | P1 |
| REG-04 | 现有 Rust/UI 测试全通过 | 回归 | P0 |
| SKILL-01 | PATH 命中优先 | Skill | P0 |
| SKILL-02 | PATH 缺失走 release 绝对路径 | Skill | P0 |
| SKILL-03 | 两者缺失明确报错 | Skill | P1 |
| SKILL-04 | Skill 覆盖全部命令组 | Skill | P0 |
| SKILL-05 | Skill 序号前置与控制规则 | Skill | P0 |

## 4. 用例详述

### 4.1 CLI 与参数

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| CLI-01 | 编译完成 | `ai-automation --help` | 可见 `start/status/version/install-service/uninstall-service/service/client/op/workflow/job/runs`；每组子命令有 `list/get/import/export` 等 |
| CMD-01 | 无 | `op run x`；`op run x --client y --inputs '{}' --inputs-file f`；`runs list --page 0`；`runs list --page-size 0` | 缺少 `--client` 退出 2；互斥参数退出 2；分页非法退出 2 |
| API-01 | 源码 | `rg "rusqlite|repo::" src/cli src/main.rs` | `src/cli` 无 `rusqlite` / `repo::` 引用；CLI 只走 `http.rs` |

### 4.2 快照

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| SNAP-01 | 测试 HTTP 服务返回 3 个 Client | `client list` | `<run>/.cli-temp/client-list.json` 存在；`schemaVersion/baseUrl/createdAtMs` 为 camelCase；`total=3`；`index=1,2,3`；表格首列 `1,2,3` |
| SNAP-02 | 返回 3 个 Client，其中 2 个含 `prod` | `client list --keyword prod` | 快照 `total=2`；`items` 是筛选后的 2 条；表格序号 1、2 |
| SNAP-03 | 返回 25 条 Run | `runs list`；`runs list --page 2`；`runs get 21` | 第 1 页 1-20；第 2 页 21-25；`get 21` 命中第 21 条；快照 `total=25` |
| SNAP-04 | 无 `client-list.json` | `client get 1` | 退出 2；stderr 含“请先执行 client list” |
| SNAP-05 | 写入 `{bad json` | `client get 1` | 退出 1；stderr 含“快照损坏” |
| SNAP-06 | 快照 `baseUrl=http://127.0.0.1:7878`；CLI 用 `--base-url http://127.0.0.1:17878` | `client get 1` | 退出 8；stderr 含两个地址 |
| SNAP-07 | 返回 1000 条 | `client list` 后立即检查目录 | 只有 `client-list.json` 和 `.lock`；无 `*.tmp.*`；JSON 可解析 |

### 4.3 锁

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| LOCK-01 | 测试服务延迟 2 秒返回 | 两个终端同时 `runs list` | 第二个等待；两个都成功后快照为后完成者；无交错写 |
| LOCK-02 | 测试服务延迟 2 秒 | 同时 `client list` 与 `runs list` | 两者并行，均在约 2 秒完成；各自快照正确 |
| LOCK-03 | 预先持有 `runs-list.lock` 6 秒 | `runs list` | 约 5 秒后退出 8；stderr 含“被占用” |

### 4.4 解析

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| RES-01 | `op list` 有 3 条 | `op get 2` | 请求 `/api/ops/{第2条ID}`；输出该 OP |
| RES-02 | OP 名称 `deploy` | `op get deploy` | 命中名称；请求对应 ID |
| RES-03 | OP ID 32 位 | `op get <id>` | 请求对应 ID；不读快照 |
| RES-04 | 快照 `total=3` | `op get 0`；`op get 4` | 均退出 7；输出总数 3 |
| RES-05 | 已执行 `op list`；某 OP 名称为 `123`，ID 为 32 位 | `op get 123`；`op get <id>` | 前者按序号解析（快照 `total=3` 时退出 7）；后者按 ID 成功；文档要求纯数字名称用 ID |
| RES-06 | `runs list` 有 5 条 | `runs get 3`；`runs get <32位ID>`；`runs get deploy` | 序号命中第 3 条；ID 命中；名称退出 2 |

### 4.5 输出

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| OUT-01 | 各列表有数据 | 五组 `list` | 列分别为：Client `#/名称/类型/描述`；OP `#/名称/版本/类型/描述`；Workflow `#/名称/版本/节点数/需更新/描述`；Job `#/名称/版本/类型/启用/目标/描述`；Runs `#/runId/名称/目标类型/状态/触发方式/开始时间/耗时` |
| OUT-02 | `runs list --format json` | 检查 JSON | `items[].index` 与表格一致；`total`、`page`、`pageSize` 存在 |
| OUT-03 | `client get 1 --format yaml` | 检查输出 | 合法 YAML；字段与 JSON 一致 |
| OUT-04 | Run `startedAtMs=1796745000000`、`durationMs=12000` | `runs list` | 开始时间为本地 `YYYY-MM-DD HH:MM:SS`；耗时为 `12.0s` |

### 4.6 执行

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| RUN-01 | OP、Client 存在 | `op run deploy --client local --inputs '{"x":1}'` | POST body 含 `clientId/inputs`；输出 `{runId}`；退出 0 |
| RUN-02 | 测试服务让 Run 先 running 后 success | `op run ... --wait` | 轮询状态；最终输出 Run JSON；退出 0 |
| RUN-03 | 测试服务让 Run 变 failed | `op run ... --wait` | 输出 Run JSON；退出 4 |
| RUN-04 | Workflow `needsUpdate=false` | `workflow run deploy --inputs '{}'` | POST 正确；输出 `{runId}` |
| RUN-05 | 已执行 `job list`，Job 存在 | `job disable 1`；`job enable 1`；`job run 1` | 输出 Job JSON；`enabled` 变化；`run` 输出 `{runId}` |

### 4.7 Runs 查询与控制

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| RUN-06 | 测试数据含各状态/触发方式/目标 | `runs list --status failed --triggered-by manual --target-kind workflow --job-kind virtual --time-range last_24h --workspace ws --version 3 --keyword deploy` | 本地过滤结果与后端 `runs_export` 同口径；按 `startedAtMs` 倒序；快照为过滤后结果 |
| RUN-07 | 已执行 `runs list`，Run 存在 | `runs get 1` | 输出完整 Run；含 `steps` |
| RUN-08 | 已执行 `runs list`，Workflow Run 含 `stepId=node-3` | `runs get 1 --node node-3` | 输出 `{runId,step,records}`；records 按 `activationSeq/retrySeq` 倒序 |
| RUN-09 | Run 不含 `node-x` | `runs get 1 --node node-x` | 退出 7 |
| RUN-10 | 25 条 Run | `runs list --page 2 --page-size 10`；`runs list --all` | 第 2 页 11-20；`--all` 25 条 |
| RUN-11 | 已执行 `runs list`，存在 failed Run | `runs rerun 1` | POST rerun；输出新 `{runId}` |
| RUN-12 | 已执行 `runs list`，重跑后 Run 变 success | `runs rerun 1 --wait` | 输出最终 Run；退出 0 |
| RUN-13 | 已执行 `runs list`，非终态 Run；交互终端 | `runs terminate 1`，输入 `YES` | POST `{force:false}`；输出结果 |
| RUN-14 | 已执行 `runs list`，非终态 Run | `runs terminate 1 --yes`；`runs terminate 1 --force` | 前者不询问；后者 POST `{force:true}` 且不询问 |
| RUN-15 | 非交互 stdin | `runs terminate 1` | 退出 2；提示 `--yes`；不发请求 |

### 4.8 导入导出

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| IO-01 | `client.yaml` 合法；已执行 `client list` | `client import`；`client export 1 --output <abs>`；再 `client import` 导出文件 | 两次导入成功；导出文件可重新导入 |
| IO-02 | `op.yaml` 合法；已执行 `op list` | `op import`；`op export 1 --output <abs>` | 同上；YAML 字段完整 |
| IO-03 | `wf.zip` 合法；已执行 `workflow list` | `workflow import`；`workflow export 1 --output <abs>`；再导入 | ZIP Base64 正确；往返成功 |
| IO-04 | `job.zip` 合法；已执行 `job list` | `job import`；`job export 1 --output <abs>` | 同上 |
| IO-05 | 目标文件已存在 | 不给 `--force`；再给 `--force` | 第一次退出 8 且不调用后端；第二次覆盖成功 |
| IO-06 | 相对路径 `out.yaml` | `client export 1 --output out.yaml` | 退出 2；提示必须是完整路径 |

### 4.9 daemon

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| DAEMON-01 | 端口空闲 | `start -c <run> --port 17878` | `<run>/daemon.json` 存在；字段 `pid/host/port/startedAtMs/version` 正确 |
| DAEMON-02 | 已启动 | `status -c <run>` | 自动读取 `daemon.json`；输出 status JSON |
| DAEMON-03 | 无 daemon | `op list -c <run>` | 退出 3；`status` 仍尝试 7878 |
| DAEMON-04 | 已启动 | 再执行 `start -c <run> --port 17878` | 退出 5；不启动第二个进程 |
| DAEMON-05 | 启动一个映像名为 `ai-automation` 但不持有 `daemon.lock` 的进程，并把其 PID 写入 `daemon.json` | `op list -c <run>` | 判定锁空闲、实例陈旧；退出 3；不连接该进程 |
| DAEMON-06 | 有 running Run | Ctrl+C | 日志出现停止流程；30 秒内退出；`daemon.json` 删除 |
| DAEMON-07 | 构造 running Run 超过 30 秒 | Ctrl+C | 30 秒后 WARN 退出；不无限等待 |
| DAEMON-08 | 正常退出 | 检查目录 | `daemon.json` 不存在；`daemon.lock` 存在但未被锁 |

### 4.10 Windows 服务

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| SVC-01 | Linux/非 Windows | `install-service` | 退出 6；提示仅 Windows |
| SVC-02 | Windows 管理员 | `install-service -c C:\ProgramData\ai-automation --name ai-automation-test --port 17878` | 服务存在；ImagePath 含 exe、`service`、`--name ai-automation-test`、`-c`、host、port；账户 LocalSystem；自动启动 |
| SVC-03 | 服务已存在 | 再次 `install-service --name ai-automation-test` | 退出 6；提示先卸载；不覆盖 |
| SVC-04 | 服务运行中 | `uninstall-service --name ai-automation-test` | 先 Stop，等 Stopped，再 Delete；运行目录保留 |
| SVC-05 | 服务运行中 | `sc stop ai-automation-test` | 服务报 StopPending 后 Stopped；`daemon.json` 删除 |
| SVC-06 | 服务启动/停止 | 查看 Windows Application 事件日志 | 有 `ai-automation` 来源的启动/停止事件 |

### 4.11 错误码

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| ERR-01 | 测试服务返回 404 `CLIENT_NOT_FOUND` | `client get <id>` | 退出 7；输出后端 code/message |
| ERR-02 | 返回 400/409 | `client import`；`runs terminate` | 退出 8；保留 code |
| ERR-03 | 返回 500 | `client list` | 退出 1；不写快照 |
| ERR-04 | 端口关闭 | `op list --base-url http://127.0.0.1:1` | 退出 3 |
| ERR-05 | 测试服务一直 running | `op run ... --wait`（缩短测试超时） | 退出 4；提示等待超时 |
| ERR-06 | 导出响应 `{}` | `client export 1 --output <abs>` | 退出 1；不创建空文件 |
| ERR-07 | 返回 `{"error":{"code":"X","message":"Y"}}` | 任意命令 | stderr 含 `X` 与 `Y`，不只 HTTP 状态 |
| ERR-08 | `--base-url http://remote:7878` | `runs export` | 输出后端 `filePath`；stderr/stdout 提示文件在后端机器 |

### 4.12 回归

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| REG-01 | daemon 运行 | `status`；`version` | 输出结构与改动前一致；`--base-url` 仍可放子命令后 |
| REG-02 | 无参数 | `ai-automation` | 等价 `start`；启动 daemon |
| REG-03 | 旧脚本 | `ai-automation run` | 退出 2；帮助提示改用 `start` / `job run` |
| REG-04 | 全量 | `cargo test`；UI Playwright 全量 | Rust 全绿；UI 全绿 |

### 4.13 Skill 文档

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| SKILL-01 | 临时目录放入桩 `ai-automation.exe`；PATH 中同时存在桩与部署路径 | 按 `SKILL.md` 片段解析并执行 `version` | 取 PATH 中最先命中的 Application；即使 `Get-Command` 返回多条也不拼接；不使用部署路径 |
| SKILL-02 | 从 PATH 移除 `ai-automation.exe`；部署路径存在 | 按 `SKILL.md` 片段解析并执行 `version` | 调用 `C:\develop\ai-automation\ai-automation.exe`；退出码 0 |
| SKILL-03 | PATH 无 exe；将 Skill 片段中的绝对路径替换为不存在路径后执行 | 运行解析片段 | 明确抛错，包含“未找到 ai-automation.exe”；不执行 version 或其他命令；不回退 debug 路径 |
| SKILL-04 | `SKILL.md` 存在 | 检索正文与命令树 | 覆盖 `start/status/version/install-service/uninstall-service/service` 与 `client/op/workflow/job/runs`；每组含 `list/get/run/import/export` 等本设计命令；示例参数与 `--help` 一致 |
| SKILL-05 | `SKILL.md` 存在 | 检索序号、终止、导入导出说明 | 明确“先 list 后用序号”；序号只在筛选快照内有效；`runs terminate` 说明 `YES`/`--yes`/`--force`；导出要求完整路径并默认拒绝覆盖 |

## 5. 通过标准

- P0 用例全部通过；P1 允许有明确记录的遗留，但不得影响主流程；P2 手工验收。
- 退出码、快照文件、stdout JSON 三类断言全部满足。
- 同一用例重复执行 3 次结果一致，无残留锁、临时文件、后台进程。
- `cargo test` 全量通过；UI 回归全量通过。
- Windows 服务安装/卸载在本机管理员环境手工验收通过。

## 6. 追溯矩阵

| 设计章节 | 用例 |
| --- | --- |
| 5.1 命令树 | CLI-01、CMD-01 |
| 5.2 错误码 | ERR-01～ERR-08 |
| 5.3 HTTP / base URL | DAEMON-02、DAEMON-03、ERR-04 |
| 5.4 输出 | OUT-01～OUT-04 |
| 5.5 快照 | SNAP-01～SNAP-07 |
| 5.6 解析 | RES-01～RES-06 |
| 5.7 实体命令 | RUN-01～RUN-05、IO-01～IO-06 |
| 5.8 Runs | RUN-06～RUN-15 |
| 5.9 文件锁 | LOCK-01～LOCK-03 |
| 5.10 实例 | DAEMON-01～DAEMON-05 |
| 5.11 daemon | DAEMON-06～DAEMON-08 |
| 5.12 服务 | SVC-01～SVC-06 |
| 5.15 Skill / 7.7 可执行文件 | SKILL-01～SKILL-05 |
| 13 兼容性 | REG-01～REG-03 |
| 8.3 不碰 DB | API-01、REG-04 |

## 补充（2026-12-10）

### 1. 增量用例

| 编号 | 名称 | 类型 | 优先级 |
| --- | --- | --- | --- |
| RUN-16 | 运行中 Node 返回实时结果 | 查询 | P0 |
| RUN-17 | Node 完成后查 step 记录 | 查询 | P0 |
| RUN-18 | 最新 StepRecord 选择 | 单元 | P1 |

### 2. 用例详述

| 编号 | 前置 | 步骤 | 期望 |
| --- | --- | --- | --- |
| RUN-16 | OP 为 Python：先 `print('live-start', flush=True)`，再 `sleep(5)`，最后 `print('live-end', flush=True)`；`op run` 已投递且未结束 | 1. 用 `runs get <runId>` 取 `steps[0].stepId`；2. 在 sleep 期间执行 `runs get <runId> --node <stepId>` | 退出 0；`status` 为 `waiting/running`；`result` 含 `live-start`；`stderr` 为字符串；`records=[]`；输出不含 `source` / `live` |
| RUN-17 | 同一 Run 已进入终态 | 再执行 `runs get <runId> --node <stepId>` | 退出 0；`status="success"`；`result` 含 `live-start` 与 `live-end`；`records` 非空；`records[0].rawOutput` 与 `result` 一致 |
| RUN-18 | 构造 Run JSON：同一 stepId 有 `(1,2)`、`(2,1)` 两条记录 | 调用 `latest_step_record` | 返回 `(2,1)`；无匹配返回 `None`；单条返回该条 |

### 3. 补充场景

| 场景 | 步骤 | 期望 |
| --- | --- | --- |
| 查询期间步骤结束 | 在 `runs get --node` 前后并发终止或等待 OP 完成，使实时接口返回 `OUTPUT_NOT_FOUND` | CLI 再调 step 记录查询接口，最终 `status` 为终态、`result` 为完整输出，退出 0；stderr 不出现 `OUTPUT_NOT_FOUND` |
| 实时接口返回终态 | 模拟实时接口 200 且 `status=success` | CLI 丢弃实时片段，再调 step 记录查询接口，输出终态 `status` 与完整 `result` |
| 步骤结果统一 | 分别查询运行中与已完成 Node | 两种情况下都只按 `status`、`result` 读取；输出不出现 `source` / `live` |
| 不存在的 stepId | `runs get <runId> --node no-such-node` | 退出 7；不请求实时接口 |
| 实时接口 400 | 构造非法 `stepId` 或序列参数 | 退出 8；保留 `VALIDATION_ERROR` |
| 实时接口 500 | 模拟读取失败 | 退出 1；保留 `INTERNAL_ERROR` |

### 4. 追溯

| 设计章节 | 用例 |
| --- | --- |
| 补充 2、3 | RUN-16 |
| 补充 2、5 | RUN-17 |
| 补充 3 | RUN-18 |
| 补充 5 | 补充场景 |
