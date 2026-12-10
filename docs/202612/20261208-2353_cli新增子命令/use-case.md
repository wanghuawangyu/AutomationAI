# CLI 新增子命令 —— 用例

## 1. 参与者

| 参与者 | 说明 |
| --- | --- |
| 运维/开发者 | 在终端执行 CLI 的用户 |
| 调用方 Agent | 读取 `skills/ai-automation-cli/SKILL.md` 并按说明调用 CLI 的自动化代理 |
| daemon | 本机 `ai-automation` 后端进程 |
| SCM | Windows 服务控制管理器 |
| 后端 API | daemon 暴露的 HTTP 接口 |
| 文件系统 | 运行目录、快照目录、导入导出文件 |

## 2. 用例总览

| 编号 | 名称 | 主要参与者 |
| --- | --- | --- |
| UC-CLI-01 | 首次启动与实例发现 | 运维、daemon |
| UC-CLI-02 | 列表查询与快照落盘 | 运维、后端 API、文件系统 |
| UC-CLI-03 | 用序号定位实体并执行 | 运维、快照、后端 API |
| UC-CLI-04 | 序号跨分页定位 Run | 运维、快照 |
| UC-CLI-05 | 用名称或 ID 定位 | 运维、后端 API |
| UC-CLI-06 | 执行 OP 并等待终态 | 运维、后端 API |
| UC-CLI-07 | 执行 Workflow | 运维、后端 API |
| UC-CLI-08 | Job 启停与执行 | 运维、后端 API |
| UC-CLI-09 | 导入与导出 | 运维、文件系统、后端 API |
| UC-CLI-10 | 查看 Run 与 Node 详情 | 运维、后端 API |
| UC-CLI-11 | 重跑整条 Run | 运维、后端 API |
| UC-CLI-12 | 普通终止 | 运维、后端 API |
| UC-CLI-13 | 强制终止 | 运维、后端 API |
| UC-CLI-14 | 快照锁冲突 | 运维、文件系统 |
| UC-CLI-15 | Windows 服务安装与卸载 | 运维、SCM |
| UC-CLI-16 | 优雅退出与服务停止 | 运维、daemon、SCM |
| UC-CLI-17 | 错误码与远程导出 | 运维、后端 API |
| UC-CLI-18 | 兼容性与迁移 | 运维 |
| UC-CLI-19 | 通过项目 Skill 调用 CLI | 调用方 Agent、运维、后端 API |

## 3. 用例详述

### UC-CLI-01 首次启动与实例发现

**前置**：运行目录不存在或为空；7878 端口空闲。

**主流程**：

1. 执行 `ai-automation start`。
2. daemon 创建 `data / logs / workspaces`，获取 `daemon.lock`。
3. 初始化数据库、恢复遗留 Run、启动调度器、绑定端口。
4. 写入 `daemon.json`。
5. 另开终端执行 `ai-automation status`，CLI 读取 `daemon.json` 并连接。
6. 执行 `ai-automation client list`，无需手工传 `--base-url`。

**异常**：

- `daemon.lock` 已被占用：退出码 5，提示已有实例。
- 端口被占用：退出码 5，提示改用 `--port`。
- `daemon.json` 存在但 PID 映像不是 `ai-automation`，或 `daemon.lock` 空闲：视为陈旧，允许覆盖。
- 非 `status/version` 命令找不到实例：退出码 3。

**后置**：`daemon.json` 存在；`daemon.lock` 由 daemon 持有。

### UC-CLI-02 列表查询与快照落盘

**前置**：daemon 已启动，存在若干 Client。

**主流程**：

1. 执行 `ai-automation client list`。
2. CLI 获取 Client 列表，按 `--keyword` 过滤。
3. 在 `<runDir>/.cli-temp/client-list.json` 写入筛选后的完整结果。
4. 终端表格首列为序号 `#`，从 1 开始。
5. 执行 `ai-automation client list --format json`，每项包含 `index`。

**异常**：

- 写快照失败：退出码 1，不打印列表。
- 请求失败：不写快照，返回 HTTP 映射错误。

**后置**：快照与终端显示的筛选结果一致；分页不影响快照。

### UC-CLI-03 用序号定位实体并执行

**前置**：已执行 `op list` 和 `client list`。

**主流程**：

1. `ai-automation op get 2`：读取 `op-list.json`，取第 2 条 ID，调用详情接口。
2. `ai-automation op export 2 --output C:\temp\op.yaml`：导出第 2 条 OP。
3. `ai-automation op run 2 --client 3 --inputs '{"name":"demo"}'`：OP 取第 2 条，Client 取 `client-list.json` 第 3 条。
4. 输出 `{runId}`。

**异常**：

- 未执行 `op list`：退出码 2，提示先 `op list`。
- 序号 0 或越界：退出码 7，输出快照总数。
- 快照 `baseUrl` 与当前连接不一致：退出码 8，提示重新 `list`。
- 纯数字 OP 名称：按序号解析，无法按名称定位，需改用 ID。

**后置**：快照不被消费命令修改。

### UC-CLI-04 序号跨分页定位 Run

**前置**：`runs list` 结果超过 20 条；已执行 `runs list --status failed`。

**主流程**：

1. `ai-automation runs list --status failed` 显示第 1 页，序号 1-20。
2. `ai-automation runs list --status failed --page 2` 显示 21-40。
3. `ai-automation runs get 21` 仍定位到筛选结果中的第 21 条。
4. `ai-automation runs rerun 21` 重跑该条。
5. `ai-automation runs terminate 21` 终止该条。

**异常**：

- 未执行 `runs list`：退出码 2。
- 序号超过快照 `total`：退出码 7。
- 快照之后新增了 Run，序号 1 仍指旧快照的最新一条，不自动漂移。

**后置**：翻页与消费命令共享同一份筛选快照。

### UC-CLI-05 用名称或 ID 定位

**前置**：存在名称 `deploy` 的 Workflow，ID 为 32 位十六进制。

**主流程**：

1. `ai-automation workflow get deploy`：按名称精确匹配。
2. `ai-automation workflow get a1b2c3d4e5f60718293a4b5c6d7e8f90`：按 ID 直接查详情。
3. `ai-automation workflow run deploy`：按名称解析后执行。

**异常**：

- 名称不存在且不是 32 位 ID：退出码 7。
- 名称是纯数字：按序号解析；没有快照时退出码 2，需改用 ID。
- 名称重复：后端名称唯一约束保证不出现；CLI 不单独处理。

**后置**：名称/ID 解析不写快照。

### UC-CLI-06 执行 OP 并等待终态

**前置**：OP 与 Client 类型匹配；OP 必填入参已提供；workspace 可解析。

**主流程**：

1. `ai-automation op run deploy --client local --inputs-file C:\temp\inputs.json --wait`
2. CLI 解析 OP 与 Client，读取 JSON 对象，POST 执行接口。
3. 默认投递后立即返回 `{runId}`；带 `--wait` 时每 500ms 查询状态。
4. Run 成功：输出完整 Run，退出码 0。
5. Run 失败/超时/取消：输出完整 Run，退出码 4。

**异常**：

- 缺少 `--client`：clap 用法错误，退出码 2。
- `--inputs` 与 `--inputs-file` 同时传：退出码 2。
- inputs 不是 JSON 对象：退出码 2。
- Client 类型不匹配：后端 400，退出码 8。
- 30 分钟未终态：退出码 4，提示稍后 `runs get`。

**后置**：新 Run 已创建；`--wait` 不改变后端执行语义。

### UC-CLI-07 执行 Workflow

**前置**：Workflow 存在、`needsUpdate=false`、op 节点已绑定 Client。

**主流程**：

1. `ai-automation workflow run deploy --inputs '{"env":"prod"}' --wait`
2. CLI 解析 Workflow，POST 执行接口。
3. 输出 `{runId}` 或最终 Run。

**异常**：

- `needsUpdate=true`：后端 409，退出码 8。
- 节点未绑定 Client：后端 400，退出码 8。
- 缺少必填入参：后端 400，退出码 8。
- workspace 缺失：后端 400，退出码 8。

**后置**：Run 的 `target.kind=workflow`。

### UC-CLI-08 Job 启停与执行

**前置**：Job 存在。

**主流程**：

1. `ai-automation job list` 查看序号、启用状态、目标。
2. `ai-automation job disable 2`：停用第 2 条，输出更新后的 Job。
3. `ai-automation job enable 2`：启用，输出更新后的 Job。
4. `ai-automation job run 2 --wait`：手工触发，输出 `{runId}` 或最终 Run。

**异常**：

- Job `needsUpdate=true`：运行时后端 409，退出码 8。
- 并发策略 `skip` 且已有在途实例：后端 409，退出码 8。
- 全局 waiting 达上限：后端 409，退出码 8。

**后置**：启停状态立即反映在详情中；调度器下一轮读取新状态。

### UC-CLI-09 导入与导出

**前置**：导入文件存在；导出目标父目录可创建。

**主流程**：

1. `ai-automation client import C:\temp\client.yaml`：读取 UTF-8，POST `{yaml}`。
2. `ai-automation client export 2 --output C:\temp\client-2.yaml`：取第 2 条，写 YAML。
3. `ai-automation workflow import C:\temp\wf.zip`：读 ZIP，Base64，POST `{zip}`。
4. `ai-automation workflow export deploy --output C:\temp\wf.zip`：解码 Base64 写 ZIP。
5. 导出成功后输出绝对路径。

**异常**：

- 导入文件不存在/不可读：退出码 1。
- 导出目标已存在且未传 `--force`：退出码 8。
- `--output` 不是绝对路径：退出码 2。
- 后端导入冲突：409，退出码 8。

**后置**：导出文件可被重新导入；父目录自动创建。

### UC-CLI-10 查看 Run 与 Node 详情

**前置**：存在一条 Workflow Run。

**主流程**：

1. `ai-automation runs get 1`：按快照序号取 runId，输出完整 Run。
2. 查看 `steps` 中的节点摘要。
3. `ai-automation runs get 1 --node node-3`：输出 `{runId, step, records}`。
4. `records` 按 `activationSeq`、`retrySeq` 倒序。

**异常**：

- Run 不存在：退出码 7。
- `stepId` 不存在：退出码 7。
- `--node` 传序号：按 stepId 查找，找不到退出码 7；`--node` 不支持序号。

**后置**：不修改 Run。

### UC-CLI-11 重跑整条 Run

**前置**：Run 处于 `success/failed/timeout/cancelled`；目标仍存在。

**主流程**：

1. `ai-automation runs rerun 3`
2. CLI 解析 runId，POST 重跑接口。
3. 输出新 `{runId}`。
4. `--wait` 时轮询新 Run 到终态。

**异常**：

- Run 未结束：后端 409，退出码 8。
- 目标已删除：后端 404，退出码 7。
- 全局 waiting 达上限：后端 409，退出码 8。
- 不提供从失败步骤重试；没有 `retry` 子命令。

**后置**：生成一条新 Run；原 Run 不变。

### UC-CLI-12 普通终止

**前置**：Run 处于 `waiting/running/terminating`。

**主流程**：

1. `ai-automation runs terminate 2`
2. CLI 解析 runId，打印 runId、名称、状态。
3. 用户输入 `YES`。
4. POST `{force:false}`，输出结果。
5. 脚本场景使用 `--yes` 跳过确认。

**异常**：

- 输入非 `YES`：退出码 2，不发请求。
- 非交互终端且未传 `--yes`：退出码 2。
- Run 已终态：后端 400，退出码 8。
- OP 正在运行：后端 409，提示改用 `--force`。

**后置**：Run 进入 `terminating` 或 `cancelled`，按后端语义收敛。

### UC-CLI-13 强制终止

**前置**：Run 处于 `running/terminating`，且需要立即停止。

**主流程**：

1. `ai-automation runs terminate 2 --force`
2. CLI 不确认，直接 POST `{force:true}`。
3. 后端杀死进程树并收敛，输出结果。

**异常**：

- 强制终止正在进行：后端 409，退出码 8。
- Run 已终态：后端 400，退出码 8。
- 同时传 `--force --yes`：按强制终止执行，不确认。

**后置**：Run 落 `cancelled`；在跑进程被杀死。

### UC-CLI-14 快照锁冲突

**前置**：两个终端同时操作同一资源。

**主流程**：

1. 终端 A 执行 `runs list`，持锁拉取列表。
2. 终端 B 执行 `runs get 2`，等待锁。
3. A 完成写盘并释放锁。
4. B 读取新快照并解析。

**异常**：

- A 超过 5 秒未完成：B 退出码 8，提示稍后重试。
- B 执行 `client list`：使用 `client-list.lock`，可与 `runs` 并行。
- 锁文件被删除：锁语义破坏；文档禁止删除锁文件。

**后置**：同一资源串行；不同资源并行。

### UC-CLI-15 Windows 服务安装与卸载

**前置**：Windows；管理员权限；exe 已部署。

**主流程**：

1. `ai-automation install-service -c C:\ProgramData\ai-automation --name ai-automation-prod`
2. CLI 创建服务，写 exe 绝对路径、`service --name ai-automation-prod` 参数、运行目录、host、port。
3. 设置描述与失败恢复（5/10/30 秒）。
4. `sc start ai-automation-prod` 启动；SCM 以同一服务名进入 `service` 分派。
5. `ai-automation uninstall-service --name ai-automation-prod` 先停止再删除。

**异常**：

- 非 Windows：退出码 6。
- 非管理员：SCM 拒绝，退出码 6。
- 服务名包含非法字符：退出码 2，不调用 SCM。
- 服务已存在：退出码 6，提示先卸载。
- 停止 10 秒未完成：退出码 6，保留注册。
- 卸载不删除运行目录、数据库、日志。

**后置**：服务可被 SCM 管理；同一运行目录手工 `start` 被拒绝。

### UC-CLI-16 优雅退出与服务停止

**前置**：daemon 正在运行，存在在途 Run。

**主流程**：

1. 终端按 Ctrl+C，或 SCM 发送 Stop。
2. daemon 发送 shutdown，调度器停止注册新任务。
3. HTTP 停止接收新请求。
4. 等待 `running/terminating` Run 收敛，最多 30 秒。
5. 删除 `daemon.json`，释放 `daemon.lock`。
6. 服务模式先报 `StopPending`，完成后报 `Stopped`。

**异常**：

- 30 秒未收敛：记 WARN 后退出；下次启动恢复。
- `waiting` Run 不等待，留给下次启动。
- 服务模式停止超时：SCM 可继续等待或强杀。

**后置**：端口释放；快照保留。

### UC-CLI-17 错误码与远程导出

**前置**：daemon 已启动；或使用 `--base-url` 指向远程实例。

**主流程**：

1. `ai-automation client get not-exist` → 退出码 7。
2. `ai-automation client import bad.yaml` → 后端 400 → 退出码 8。
3. daemon 停止后 `ai-automation op list` → 退出码 3。
4. 快照 baseUrl 不一致 → 退出码 8。
5. `ai-automation runs export --output C:\exports\runs.xlsx --base-url http://remote:7878` → 文件写在后端机器，CLI 提示路径归属。

**异常**：

- 后端 5xx → 退出码 1。
- JSON/YAML 解析失败 → 退出码 1。
- 快照损坏 → 退出码 1。

**后置**：错误输出统一 `错误 [CODE]: message`；保留后端错误码。

### UC-CLI-18 兼容性与迁移

**前置**：旧版本使用 `ai-automation run` 启动 daemon。

**主流程**：

1. `ai-automation` 无参数 → 等价 `start`。
2. `ai-automation start` → 启动 daemon。
3. `ai-automation status --base-url http://127.0.0.1:7878` → 仍可用。
4. 旧脚本 `ai-automation run` → 不再作为 `start` 别名；提示改用 `start` 或 `job run`。

**异常**：

- 旧脚本未迁移：命令解析失败，退出码 2。
- 旧运行目录：直接复用，无数据库迁移。

**后置**：现有 `status/version` 输出不变；数据库不变。

### UC-CLI-19 通过项目 Skill 调用 CLI

**前置**：项目内存在 `skills/ai-automation-cli/SKILL.md`；调用方已读取该 Skill；目标机器为 Windows。

**主流程**：

1. 调用方按 Skill 的 PowerShell 片段解析可执行文件：先查 PATH 中的 `ai-automation.exe`。
2. PATH 命中时使用该路径；未命中时使用 `C:\develop\ai-automation\ai-automation.exe`。
3. 执行 `& $exe version`，确认程序可运行。
4. 按 Skill 命令树执行查询或动作，例如 `client list`、`op run`、`runs get`。
5. 需要序号时，先执行对应 `list`，再在同一快照内使用序号。
6. 导入导出使用完整路径；覆盖已有文件时显式 `--force`。
7. 需要 Node 详情时执行 `runs get <ref> --node <stepId>`；需要停止运行时按普通/强制终止规则处理。

**异常**：

- PATH 与 release 绝对路径都不存在：Skill 明确报错并停止，不回退 debug 产物或直接 HTTP。
- PATH 中的版本与预期不符：提示版本差异，由调用方确认是否改用绝对路径。
- 序号使用前未 `list`：退出码 `2`，按 Skill 提示先 `list`。
- 快照 `baseUrl` 不一致：退出码 `8`，重新 `list`。
- Windows 服务命令在非 Windows 执行：退出码 `6`。

**后置**：调用方只通过 CLI 完成操作；未直接访问数据库或后端 HTTP；未修改 PATH 或安装程序。

## 4. 状态关系

### 4.1 Run 状态

```text
waiting → running → success
                  ├→ failed
                  ├→ timeout
                  ├→ cancelled
                  └→ terminating → cancelled
```

- `--wait` 只把 `success` 视为成功；其余终态退出码 4。
- `runs terminate` 普通终止可能经过 `terminating`；`--force` 直接收敛。

### 4.2 快照状态

```text
不存在 → list 成功 → 有效
有效 → list 成功 → 覆盖为新快照
有效 → 文件损坏/版本不符 → 损坏（需重新 list）
有效 → baseUrl 变化 → 不可用（需重新 list）
有效 → 锁被占用 → 等待/超时
```

- 快照没有“过期”自动判定；只校验 `baseUrl`、版本和结构。
- 消费命令不修改快照。

## 补充（2026-12-10）

### UC-CLI-20 查询 Node 结果（运行中/已完成）

**前置**：Run 存在，`steps` 包含目标 `stepId`；该 Node 的最新记录可能处于 `waiting/running`，也可能已终态。

**主流程**：

1. 执行 `ai-automation runs get <runId|序号> --node <stepId>`。
2. CLI 先取 Run 详情，校验 `stepId` 存在。
3. 调用 `GET /api/runs/{runId}/steps/{stepId}`（step 记录查询接口）取当前记录与状态。
4. 取该 `stepId` 下 `(activationSeq, retrySeq)` 最大的记录。
5. 记录为 `waiting/running`，CLI 请求 `GET /api/runs/{runId}/steps/{stepId}/output`，显式带 `activationSeq`、`retrySeq`、`stdoutOffset=0`、`stderrOffset=0`。
6. 接口返回 `200`，CLI 追加 `stdout/stderr`；`hasMore=true` 时用新 offset 继续读取，直到当前 EOF。
7. 按统一结构输出：

```json
{
  "runId": "...",
  "step": "node-3",
  "status": "running",
  "activationSeq": 1,
  "retrySeq": 1,
  "result": "执行中已产生的输出",
  "stderr": "",
  "hasMore": false,
  "records": []
}
```

8. 记录已终态时，直接使用第 3 步 step 记录查询接口返回的结果；步骤结束后再次执行同一命令，`status` 为终态，`result` 为完整输出，`records` 为 step 记录。
9. 用户只按 `status` 与 `result` 读取，不需要知道本次结果来自实时输出接口还是 step 记录查询接口。

**异常**：

- 实时接口返回 `404 OUTPUT_NOT_FOUND`：说明查询期间步骤已结束，CLI 再调 step 记录查询接口，不向用户暴露 404。
- 实时接口返回 `200` 但 `status` 已终态：丢弃实时片段，再调 step 记录查询接口。
- `stepId` 不存在：退出码 `7`。
- 实时接口参数错误：退出码 `8`。
- 实时接口 5xx：退出码 `1`。
- `RUN_NOT_FOUND` / `STEP_NOT_FOUND`：保留后端错误码，退出码 `7`。
- `--node` 不支持序号，仍只接受 `stepId`。

**后置**：不修改 Run、StepRecord 或实时结果文件；只读查询。

**与既有用例的关系**：

- `UC-CLI-10` 的终态 Node 查询流程继续有效。
- 本节补充运行中分支，并替代 `UC-CLI-10` 中“所有 Node 都直接查数据库”的旧口径。
- CLI 全程通过 HTTP 接口查询，不直接读取 SQLite；输出不返回 `source` / `live`，数据来源对用户透明。
