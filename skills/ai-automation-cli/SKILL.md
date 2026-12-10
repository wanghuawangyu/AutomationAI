---
name: ai-automation-cli
description: 通过 ai-automation.exe 管理 AI Automation 的 Client、OP、Workflow、Job、运行历史与 Windows 服务。用户要求查看/执行工作流、导入导出配置、查询或控制 Run、安装/卸载服务时使用。
---

# AI Automation CLI

本 Skill 只说明如何调用 `ai-automation.exe`。不要在 Skill 内直接访问 SQLite，也不要绕过 CLI 直接请求后端 HTTP。

> 本 Skill 对应当前已实现的 CLI 子命令；`client / op / workflow / job / runs` 与 Windows 服务命令均已可用。

## 1. 可执行文件解析

按以下顺序解析，命中即停止：

1. PATH 中存在 `ai-automation.exe`：使用 `Get-Command` 返回的 Application 路径。
2. PATH 中不存在：使用 release 脚本 `.build\release.ps1` 定义的部署绝对路径 `C:\develop\ai-automation\ai-automation.exe`。
3. 上述绝对路径指 release 脚本的 `$DstExe` 部署路径；`D:\cargo_target\release\ai-automation.exe` 构建产物不是 Skill 的回退路径。
4. 两者都不存在：输出明确错误并停止，不回退 debug 产物、其他目录或直接 HTTP。

```powershell
$cmd = Get-Command ai-automation.exe -CommandType Application -ErrorAction SilentlyContinue |
    Select-Object -First 1
$exe = if ($cmd) { $cmd.Source } else { 'C:\develop\ai-automation\ai-automation.exe' }
if (-not (Test-Path -LiteralPath $exe)) {
    throw "未找到 ai-automation.exe：PATH 与 $exe 均不可用，请先执行 .build\release.ps1"
}
& $exe version
```

规则：

- 始终用 `& $exe <args>` 调用，路径含空格时也不要拼接字符串执行。
- 调用前先执行 `version`；PATH 中的版本与预期不符时提示调用方，由调用方确认是否改用绝对路径。
- 不自动安装、不自动构建、不修改 PATH。
- 不把 `ai-automation` 当作目录或脚本；本次只使用 `ai-automation.exe`。

## 2. 连接与全局参数

| 参数 | 用途 |
| --- | --- |
| `-c, --run-dir <目录>` | 运行目录；读取 `<runDir>\daemon.json`，`start` 也用它确定运行目录 |
| `--base-url <URL>` | 显式后端地址，优先级最高 |
| `--host <地址>` | `start / service / install-service` 使用，默认 `127.0.0.1` |
| `--port <端口>` | `start / service / install-service` 使用，默认 `7878` |
| `--static <目录>` | `start` 的静态资源目录 |

连接优先级：

1. `--base-url`。
2. `-c` 运行目录下的 `daemon.json`；`host=0.0.0.0` 或 `::` 时连接 `127.0.0.1`。
3. `status / version` 未发现实例时兜底 `http://127.0.0.1:7878`；其他命令退出码 `3`。

默认运行目录为 `~/.ai-automation`；未传 `-c` 时使用该目录。

## 3. 命令树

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
   ├─ list [筛选参数] [--page N] [--page-size N] [--all] [--format json|yaml]
   ├─ get <runId|序号> [--node <stepId>]
   ├─ rerun <runId|序号> [--wait]
   ├─ terminate <runId|序号> [--force] [--yes]
   └─ export --output <完整 XLSX 路径> [筛选参数] [--force]
```

## 4. 序号与快照

序号来自上一次对应资源的 `list`，不是实时列表：

1. 先执行对应资源的 `list`（`client list` / `op list` / `workflow list` / `job list` / `runs list`）。
2. 列表成功后，快照写入 `<runDir>/.cli-temp/<kind>-list.json`。需要按序号操作时，必须同时保留/记录本次列表输出，先反查序号对应哪一项，再执行 `get/run/enable/disable/rerun/terminate`。
3. 每个资源一个快照文件；Client、OP、Workflow、Job、Runs 的序号不能混用。
4. 同一资源的 `list` 与按序号操作必须串行，不要并行执行；不同资源可以各自 `list`，但不要在未保存列表结果时凭记忆使用序号。

规则：

- 实体（Client / OP / Workflow / Job）：纯数字且长度小于 32 视为序号；32 位十六进制视为 ID；其他字符串先按名称精确匹配，再按 ID。
- Run：只接受 32 位 ID 或 `runs list` 序号；传名称退出码 `2`，不做名称反查。
- 序号在“筛选后的完整结果”内从 1 连续编号；翻页不改变序号。
- 快照只读，不回退实时列表；缺失退出码 `2`，损坏退出码 `1`，越界退出码 `7`。
- 快照 `baseUrl` 与当前连接地址不一致时退出码 `8`，重新 `list`。
- 同一资源一把锁；锁占用每 100ms 重试，最多 5 秒，超时退出码 `8`。
- 实体名称本身是纯数字时，名称与序号冲突，必须改用 ID。

## 5. 输出

- 列表默认精简表格，首列为序号。
- 详情默认格式化 JSON。
- 查询命令支持 `--format json|yaml`。
- 动作命令输出后端结果或 `{runId}`；`--wait` 时输出最终 Run。
- Client / OP / Workflow / Job 的 `list` 支持 `--keyword`，按名称和描述不区分大小写匹配，默认输出全部匹配项；传 `--page` / `--page-size` 才分页。
- `runs list` 支持 `--status / --triggered-by / --target-kind / --job-kind / --time-range / --workspace / --version / --keyword`，默认第 1 页、每页 20 条；`--all` 输出全部匹配项。
- 错误统一输出到 stderr：`错误 [CODE]: message`。

## 6. 执行语义

```powershell
# OP：必须指定 Client
& $exe op run deploy --client local --inputs '{"env":"prod"}'

# Workflow
& $exe workflow run deploy --inputs-file C:\temp\inputs.json --wait

# Job
& $exe job run nightly --wait

# 重跑整条 Run
& $exe runs rerun 3 --wait
```

- `op run / workflow run / job run / runs rerun` 默认投递后立即返回 `{runId}`。
- 显式 `--wait` 才轮询终态；`success` 退出 0，`failed / timeout / cancelled` 退出 4。
- 不提供失败步骤重试；需要重试时重跑整条 Run。
- `--inputs` 接收 JSON 字符串；`--inputs-file` 接收完整 JSON 文件路径；两者互斥。`--workspace` 可选。

## 7. 导入导出

```powershell
& $exe client import C:\imports\client.yaml
& $exe client export 1 --output C:\exports\client.yaml

& $exe workflow import C:\imports\workflow.zip
& $exe workflow export 1 --output C:\exports\workflow.zip --force

& $exe runs export --output C:\exports\runs.xlsx --status failed
```

- `--output` 必须是完整文件路径；父目录自动创建。
- 目标文件已存在时默认退出 `8`；显式 `--force` 才覆盖。
- Client / OP 导入 YAML；Workflow / Job 导入 ZIP。
- `runs export` 由后端写 XLSX；使用远程 `--base-url` 时文件落在后端机器。

## 8. Runs 查询与控制

```powershell
& $exe runs list --status failed --page 1 --page-size 20
& $exe runs get 1
& $exe runs get 1 --node node-3
& $exe runs terminate 1          # 交互输入 YES
& $exe runs terminate 1 --yes    # 跳过确认
& $exe runs terminate 1 --force  # 强制终止，不再确认
```

- `runs get` 输出完整 Run，含 `steps` 摘要。
- `--node <stepId>` 查询该 Node 的结果，统一返回 `{runId, step, status, activationSeq, retrySeq, result, stderr, hasMore, records}`，不暴露数据来源。
- CLI 先调 step 记录查询接口取状态：`waiting/running` 时再读实时输出接口，`result` 是查询时已产生的 stdout 片段；已终态或实时接口返回 `404 OUTPUT_NOT_FOUND` 时，`result` 是 step 记录查询接口返回的 `rawOutput`。用户只需读 `status` 与 `result`，不用关心 CLI 内部走哪个接口。
- 运行中结果不持续跟随；步骤结束后重新执行同一命令即可拿到完整结果。
- `records` 字段始终存在：运行中为空数组，已结束时为按 `activationSeq/retrySeq` 倒序的完整记录；`stderr` 运行中为实时 stderr，已结束时为 `null`。
- 普通终止对 `waiting` 直接取消，对 Workflow `running` 进入 `terminating`；OP 正在运行返回退出码 `8`，此时使用 `--force`。
- `--force` 直接杀死在跑 OP 进程树并收敛。
- 非交互 stdin 下普通终止必须传 `--yes`，否则退出 `2`。

## 9. Windows 服务

仅 Windows：

```powershell
& $exe install-service -c C:\ProgramData\ai-automation --name ai-automation-prod --port 7878
& $exe uninstall-service --name ai-automation-prod
& $exe service -c C:\ProgramData\ai-automation --name ai-automation-prod
```

- `install-service` 的 `-c` 可选，默认 `C:\ProgramData\ai-automation`；显式传入时必须是绝对路径。
- 自定义 `--name` 会写入服务 ImagePath，`service` 必须使用同名。
- 安装/卸载需要管理员权限；非 Windows、非管理员、SCM 错误退出码 `6`。
- 卸载不删除运行目录、数据库和日志。

## 10. 退出码

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 通用失败：IO、JSON/YAML 解析、5xx、快照损坏 |
| 2 | 用法错误、缺少快照、非终端未 `--yes` |
| 3 | 未发现 daemon 或连接失败 |
| 4 | `--wait` 非成功终态或等待超时 |
| 5 | 启动失败：已有实例、端口占用、运行目录不可用 |
| 6 | 服务失败：非 Windows、非管理员、SCM 错误 |
| 7 | 目标不存在或序号越界 |
| 8 | 校验/冲突：400/409、锁占用、`baseUrl` 不匹配、文件已存在 |

## 11. 禁止事项

- 不直接执行 `sqlite3` 或访问 `data.db`。
- 不绕过 CLI 直接 `Invoke-RestMethod` 调后端，除非用户明确要求排查接口。
- 不在未执行对应 `list` 的情况下使用序号。
- 不静默覆盖导入导出文件；必须让用户显式使用 `--force`。
- 不自动 `git commit` / `git push`。
- 不修改 PATH、不安装服务、不卸载服务，除非用户明确要求。
