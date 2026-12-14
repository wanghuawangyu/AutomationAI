# 强制终止运行 —— 集成测试用例

## 1. 测试范围

覆盖：

- 运行历史列表、Workflow 详情、OP 执行详情的终止入口与弹窗。
- `POST /api/runs/{runId}/terminate` 的 `force` 参数、成功/失败响应。
- 手工强制终止的进程树 kill、状态收敛、迟到回调抑制、失败重试。
- 服务重启自动终止与遗留 waiting Run 不处理。
- 普通终止、重跑、重试、can-retry 回归。

不覆盖：

- 跨机器远程 kill。
- 非本机 daemon 启动的进程。
- 新增审计表/页面。
- WebSocket / SSE。

## 2. 公共前置与工具

### 2.1 后端与页面

- 后端：`cargo build` 生成的 `ai-automation`，独立 `--run-dir` + 独立端口 + 全新 SQLite。
- 页面：`resource/ui/index.html`，由后端静态资源提供。
- UI 驱动：Python + Playwright，沿用 `tests/ui/conftest.py` 的 `find_exe`、`free_port`、`api_request`、`wait_terminal`。
- 每个用例独立后端进程，避免进程注册、Run 状态互相污染。

### 2.2 建议的测试辅助

| 辅助 | 作用 |
| --- | --- |
| `create_long_op(seconds=60, spawn_child=True)` | 创建会 sleep 并派生子进程的 OP；子进程周期性写 heartbeat 文件 |
| `create_workflow_parallel_ops(n=2)` | 创建同一轮并行多个长 OP 的 Workflow |
| `start_run(target)` | 通过现有 API 启动 Run，返回 `runId` |
| `wait_running(run_id)` | 轮询到 `status='running'` 且目标 step `status='running'` |
| `read_registry(run_id)` | 读取 `.ai_auto_proc` 下对应注册文件 |
| `assert_process_gone(pid)` | 按平台断言 PID 不存在 |
| `assert_heartbeat_stopped(path, ms=1500)` | 断言 heartbeat 文件不再增长 |
| `api_request(..., body=...)` | 现有 helper 已支持 JSON body |
| `db_query(sql)` | 直接读测试 SQLite，断言 step/Run 字段 |

### 2.3 判定原则

- UI 断言以用户可见 DOM 为准：按钮文案、顺序、禁用状态、弹窗显隐。
- API 断言以 HTTP 状态码 + JSON 字段为准。
- 进程断言以“进程不存在 + heartbeat 停止”双重确认为准，不能只看 DB。
- 迟到回调断言必须等待超过原 OP 的完成时间，确认没有二次覆盖。
- 所有时间等待必须有界；失败时输出 Run/step/注册文件/日志快照。

## 3. 用例清单

| 编号 | 类型 | 用例 | 优先级 | 关联验收 |
| --- | --- | --- | --- | --- |
| UI-FT-01 | UI | 终止弹窗按钮布局 | P0 | 1 |
| UI-FT-02 | UI | 强制终止 YES 校验 | P0 | 2 |
| UI-FT-03 | UI | 二次确认取消不请求 | P1 | 3 |
| UI-FT-04 | UI | 普通终止不带 body | P0 | 4 |
| UI-FT-05 | UI | 强制终止发送 `force:true` | P0 | 2、4 |
| UI-FT-06 | UI | OP running 普通确认置灰 | P0 | 5、17 |
| UI-FT-07 | UI | terminating 直达强制确认 | P0 | 9、17 |
| UI-FT-08 | UI | 强制成功关闭并刷新 | P1 | 3、7 |
| UI-FT-09 | UI | 强制失败保留页面 | P1 | 3、10 |
| API-FT-01 | API | 无 body/空对象/`force:false` 走普通终止 | P0 | 4 |
| API-FT-02 | API | `force` 非布尔 400 | P1 | 4 |
| API-FT-03 | API | OP running 普通 409 / 强制成功 | P0 | 5、6、7 |
| API-FT-04 | API | waiting Run 强制终止 | P1 | 5 |
| API-FT-05 | API | Workflow 多并行 OP 强杀 | P0 | 8 |
| API-FT-06 | API | terminating 升级 | P0 | 9 |
| API-FT-07 | API | 强制失败部分收敛 | P0 | 10 |
| API-FT-08 | API | 失败后重试剩余 running | P0 | 10 |
| API-FT-09 | API | 并发强制 409 | P1 | 10、17 |
| API-FT-10 | API | 终态拒绝 | P1 | 18 |
| API-FT-11 | API/DB | 强制终止保留已产生 stdout/stderr | P0 | 6、19 |
| API-FT-12 | API/FS | 强制终止清理 `.main/.origin`，失败保留 | P0 | 20、21 |
| ENG-FT-01 | Engine/DB | 迟到 success/failed/timeout 不覆盖 | P0 | 11 |
| ENG-FT-02 | Engine | 强杀后不再派发后继节点 | P0 | 11 |
| ENG-FT-03 | Engine/API | 强杀后释放并发名额 | P1 | 12 |
| ENG-FT-04 | Engine | 终态写入与强杀互斥 | P0 | 15 |
| PROC-FT-01 | Process | Windows 进程树 kill | P0 | 16 |
| PROC-FT-02 | Process | Linux 进程组 kill | P0 | 16 |
| PROC-FT-03 | Process | PID 复用不误杀 | P0 | 15 |
| PROC-FT-04 | Process | 注册文件缺失 | P1 | 10 |
| PROC-FT-05 | Process | 探测错误不误杀 | P1 | 15 |
| START-FT-01 | Startup | 重启收敛 running/terminating | P0 | 13 |
| START-FT-02 | Startup | 遗留 waiting 不取消 | P1 | 14 |
| START-FT-03 | Startup | kill 失败不阻塞启动 | P1 | 15 |
| REG-FT-01 | Regression | 普通终止行为不变 | P0 | 18 |
| REG-FT-02 | Regression | 重跑/重试/can-retry 回归 | P1 | 18 |
| REG-FT-03 | Regression | 短任务正常完成且注册文件清理 | P0 | 16、18 |
| REG-FT-04 | Regression | 正常执行清理 `.main/.origin` | P0 | 20、21 |

## 4. UI 用例详述

### UI-FT-01 终止弹窗按钮布局

**步骤**

1. 创建并启动一个长 OP Run，等待 `status='running'`。
2. 在运行历史列表点击“终止”。
3. 断言 `#terminateModal` 可见。
4. 读取 `#terminateModal .modal-foot` 内按钮顺序与样式。

**期望**

- 从左到右：`强制终止`、右侧按钮组 `确认终止`、`取消`。
- `强制终止` 在左，`确认终止` 与 `取消` 靠右。
- `强制终止` 使用红色实心样式；`确认终止` 为中性按钮。
- 弹窗正文同时说明普通终止与强制终止后果。

### UI-FT-02 强制终止 YES 校验

**步骤**

1. 打开终止弹窗，点击“强制终止”。
2. 断言 `#forceTerminateModal` 可见，`#forceConfirmBtn` 初始禁用。
3. 依次输入：空、`yes`、`Yes`、`Y E S`、`NO`、`YESX`。
4. 每次断言确认按钮仍禁用。
5. 输入 ` YES `（首尾空格）。
6. 断言确认按钮启用。
7. 清空后输入 `YES`，再次断言启用。

**期望**

- 仅 trim 后严格等于 `YES` 时启用。
- 不做大小写转换、不做拼写容错。
- 允许粘贴；粘贴后仍按严格匹配。

### UI-FT-03 二次确认取消不请求

**步骤**

1. 打开终止弹窗，点击“强制终止”。
2. 点击二次确认的“取消”。
3. 监听 `page.on('request')`，统计 `/terminate` 请求。

**期望**

- 二次确认关闭。
- 普通终止弹窗仍保持打开（若从普通弹窗进入）。
- 不产生 `/terminate` 请求。
- 页面 Run 状态不变。

### UI-FT-04 普通终止不带 body

**步骤**

1. 创建一个 `running` 且界面显示“终止”的 Run（如 Workflow 长任务）。
2. 点击“终止”，再点击“确认终止”。
3. 捕获请求。

**期望**

- 方法 `POST`，路径 `/api/runs/{runId}/terminate`。
- `post_data` 为空或 `null`。
- 不包含 `force:true`。
- 成功后列表刷新，Run 进入原有普通终止状态。

### UI-FT-05 强制终止发送 `force:true`

**步骤**

1. 启动长 OP Run。
2. 打开终止弹窗 → 强制终止 → 输入 `YES` → 确认。
3. 捕获请求。

**期望**

- 请求体 JSON 为 `{"force":true}`。
- 请求期间 `#forceConfirmBtn` 与 `#forceCancelBtn` 禁用，确认文案“终止中…”。
- 响应成功后关闭强制确认与普通弹窗；若从详情发起，退出详情；刷新列表。

### UI-FT-06 OP running 普通确认置灰

**步骤**

1. 创建 target=OP 且 step `running` 的 Run。
2. 在运行历史列表点击“终止”打开弹窗。
3. 进入该 Run 的 OP 执行详情，断言头部 `#opActionButtons` 提供“终止”，点击同样打开弹窗。

**期望**

- 列表与 OP 详情均可打开弹窗，不再 alert 阻止。
- `#normalTerminateBtn` 禁用，title 包含“OP 正在运行，请使用强制终止”。
- `#forceTerminateBtn` 可用。
- 点击强制终止可进入二次确认。

### UI-FT-07 terminating 直达强制确认

**步骤**

1. 创建 Workflow Run，普通终止使其进入 `terminating`。
2. 在列表和详情分别查看操作按钮。
3. 点击“强制终止”。

**期望**

- 列表/详情显示红色“强制终止”。
- 点击后直接打开 `#forceTerminateModal`，不经过普通终止弹窗。
- 普通终止入口不出现。

### UI-FT-08 强制成功关闭并刷新

**步骤**

1. 启动长 OP Run，打开详情。
2. 执行强制终止并等待 200。
3. 断言弹窗、详情、列表。

**期望**

- 两个弹窗均关闭。
- 详情视图退出。
- 列表刷新后该 Run 显示 `cancelled`。
- step 显示 `cancelled`，错误信息为“强制终止”。

### UI-FT-09 强制失败保留页面

**步骤**

1. 构造一个会返回 `409 FORCE_TERMINATE_FAILED` 的 Run（例如删除一个 running step 的注册文件）。
2. 打开详情，执行强制终止。
3. 捕获 alert 文案与页面状态。

**期望**

- 展示后端错误 message。
- 强制确认弹窗关闭；若从普通弹窗进入，普通弹窗保留。
- 不关闭详情，不把失败当成功。
- 列表刷新后状态以后端为准（仍 `running` 或 `terminating`）。
- 可再次打开强制确认重试。

## 5. API / DB 用例详述

### API-FT-01 默认 `force=false`

**步骤**

1. 对 running Run 分别发送：
   - 无 body；
   - `{}`；
   - `{"force":false}`。
2. 观察 Run/step 与进程。

**期望**

- 三者均走普通终止。
- 不 kill 在跑 OP。
- Workflow 可能进入 `terminating`；target=OP 且 step running 返回 `409 RUN_NOT_TERMINABLE`。
- 不写 `error='强制终止'`。

### API-FT-02 `force` 非布尔 400

**步骤**

分别发送 `{"force":"true"}`、`{"force":1}`、`{"force":null}`、`[]`。

**期望**

- 返回 `400 VALIDATION_ERROR`。
- Run/step/进程状态不变。

### API-FT-03 OP running 普通 409 / 强制成功

**步骤**

1. 启动 target=OP 长任务，等待 step running。
2. 普通终止：期望 `409 RUN_NOT_TERMINABLE`。
3. 强制终止：期望 200。
4. 查询 Run/step，检查进程与注册文件。

**期望**

- 强制终止后 Run `cancelled`、`terminated_by='cancelled'`。
- step `cancelled`、`timed_out=0`、`exit_code` 为空。
- 若脚本已输出内容：`raw_output` 等于 kill 前 stdout；`error` 以 kill 前 stderr 开头、以“强制终止”结尾；无 stderr 时 `error='强制终止'`。
- 进程不存在，heartbeat 停止。
- 执行器收尾后注册文件被删除；本次 `.main-*` / `.origin-*` 与结果目录已从 workspace/runDir 删除。

### API-FT-04 waiting Run 强制终止

**步骤**

1. 创建一个 waiting Run（设置未来 `scheduled_at` 或暂停调度，避免被 Scheduler 立即启动）。
2. 发送 `{"force":true}`。

**期望**

- 无进程 kill。
- waiting step → `cancelled`，error 为空。
- Run → `cancelled`、`terminated_by='cancelled'`。
- 返回 200。

### API-FT-05 Workflow 多并行 OP 强杀

**步骤**

1. 创建 Workflow：start → 两个并行长 OP。
2. 启动并等待两个 step 都 running。
3. 发送强制终止。
4. 等待 API 返回，检查两个进程/心跳/DB。

**期望**

- 两个进程都被 kill，均无残留。
- 两个 running step 均 `cancelled`，各 step 的 `raw_output` 保留各自 kill 前 stdout，`error` 末尾为“强制终止”。
- 其他 waiting step 均 `cancelled`、error 为空。
- Run 立即 `cancelled`，不进入 `terminating`。
- 两个 step 的 `.main-*` / `.origin-*` 均已清理。

### API-FT-06 terminating 升级

**步骤**

1. Workflow 两个并行长 OP。
2. 普通终止，等待 Run `terminating`。
3. 发送 `{"force":true}`。

**期望**

- 不被 `terminating` 幂等 200 吞掉。
- 剩余 running OP 被 kill。
- Run `cancelled`，step `error` 末尾为“强制终止”，部分输出已回写。
- 不再等待自然收敛。

### API-FT-07 强制失败部分收敛

**步骤**

1. Workflow 两个并行长 OP。
2. 删除其中一个 step 的注册文件（失败原因 `PROCESS_NOT_FOUND`），或把注册文件 `identity` 置空（`IDENTITY_UNKNOWN`）。
3. 发送强制终止。

**期望**

- 返回 `409 FORCE_TERMINATE_FAILED`。
- `details.failedSteps` 包含失败 step 与原因。
- 可 kill 的 step 已 `cancelled`，输出已回写，`error` 末尾为“强制终止”；其结果目录与 `.main/.origin` 已清理。
- 失败 step 仍 `running`，其 stdout/stderr、`.main/.origin` 保留。
- waiting step 已 `cancelled`，不恢复。
- Run 为 `terminating`（Workflow）或 `running`（OP）。

### API-FT-08 失败后重试剩余 running

**步骤**

1. 在 API-FT-07 基础上，补齐失败 step 的可验证注册。
2. 再次发送 `{"force":true}`。

**期望**

- 只处理仍 running 的 step。
- 无法补齐注册时，不把自然退出当作可验证成功；改为重启服务，由启动恢复收敛。
- 已 cancelled 的 step 不重复写 error；其 `.main/.origin` 不重复清理。
- 重试成功时，新 kill 的 step 回写部分输出并清理 `.main/.origin`。
- 全部确认退出后 Run `cancelled`、`terminated_by='cancelled'`。
- 返回 200。

### API-FT-09 并发强制 409

**步骤**

1. 启动长 OP，发送第一个强制终止但不等待完成。
2. 立即发送第二个强制终止。

**期望**

- 第二个返回 `409 FORCE_TERMINATE_IN_PROGRESS`。
- 只有一个强杀流程实际执行。
- 第一个完成后 Run 正确收敛。

### API-FT-10 终态拒绝

**步骤**

对 `success/failed/timeout/cancelled` 的 Run 分别发送普通与强制终止。

**期望**

- 均返回 `400 VALIDATION_ERROR`。
- 状态不变。

### API-FT-11 强制终止保留已产生 stdout/stderr

**步骤**

1. 启动一个长 OP：先向 stdout 打印 `before-stdout`，向 stderr 打印 `before-stderr`，再 `sleep` 60 秒。
2. 等待两段文本写入结果目录，确认 step `running`。
3. 发送 `{"force":true}`，等待 200。
4. 查询 step 的 `raw_output`、`error`，打开步骤详情查看终端输出。

**期望**

- `raw_output` 包含 `before-stdout`。
- `error` 包含 `before-stderr`，且 `trim_end` 后的最后一行是 `强制终止`；顺序为 stderr 在前、终止原因在后。
- 若 stderr 为空，`error` 恰好为 `强制终止`。
- 步骤详情先展示 stdout，再展示 stderr 与终止原因，不显示“无输出”。
- `exit_code` 为空，`timed_out=0`。

### API-FT-12 强制终止清理 `.main/.origin`，失败保留

**步骤**

1. 启动长 OP，确认 workspace 下存在 `.main-<execId>-*`；prompt 模式另确认 `.origin-<execId>-*`。
2. 强制终止成功，检查 workspace。
3. 另起一个 Workflow 两个并行长 OP，删除其中一个注册文件制造 kill 失败，再强制终止。
4. 检查成功 step 与失败 step 的文件。

**期望**

- 成功终止后，本次 `execId` 的 `.main-*` / `.origin-*` 和 `.ai_auto_result-*` 不存在；其它执行的同类文件不受影响。
- 部分失败时，成功 kill 的 step 文件与结果目录已清理；失败 step 仍 running 时，其 `.main-*` / `.origin-*` 和结果目录仍保留。
- 重试成功后再清理失败 step 的文件。
- 清理失败只记日志，step/Run 仍为 `cancelled`。

## 6. Engine / DB 用例详述

### ENG-FT-01 迟到完成不覆盖

**步骤**

1. 启动长 OP，等待 running。
2. 强制终止成功。
3. 等待原 OP 的完成时间过去（或让脚本在 kill 后仍尝试写结果）。
4. 查询 step/Run。

**期望**

- step 始终 `cancelled`，`raw_output` 与 `error` 不被迟到结果清空；`error` 末尾仍为“强制终止”。
- Run 始终 `cancelled`、`terminated_by='cancelled'`。
- 不出现 `success/failed/timeout` 覆盖。
- `finish_step` 条件更新返回 0 行；`finalize_run` 条件更新返回 0 行。

### ENG-FT-02 强杀后不再派发后继节点

**步骤**

1. Workflow：start → 长 OP A → OP B。
2. A running 时强制终止。
3. 观察 B 是否产生 step 记录/进程/心跳。

**期望**

- B 不产生新的 running step。
- 不启动 B 的进程。
- Run 已 `cancelled`。
- Engine 任务退出，不再写终态。

### ENG-FT-03 强杀后释放并发名额

**步骤**

1. 设置较小 `running_max`（如 1）。
2. 启动 Run A 长任务并强制终止。
3. 再启动 Run B。

**期望**

- A 强杀成功后 `activeRuns` 不再包含 A。
- B 可以被调度并进入 running。
- `/api/system/status` 的 `activeRuns` 正确下降。

### ENG-FT-04 终态写入与强杀互斥

**步骤**

1. 构造一个即将正常完成的 Run，在 `engine_finalize` 取得读锁前设置测试延迟。
2. 同时发起强制终止，让强制分支先取得 `dispatch_gate.write` 并完成 `arm_force`。
3. 释放 Engine 的终态写入。

**期望**

- Engine 的 `engine_finalize` 等待写锁释放；取得读锁后看到 `force_pending`，返回 0，不写 `success/failed/timeout`。
- 强制终止成功，Run 为 `cancelled`，被 kill 的 step 为 `cancelled`，部分输出已回写，`error` 末尾为“强制终止”。
- 不出现 Run `success` 与 step `cancelled` 并存的矛盾状态；若 Engine 先拿到读锁并完成 success，强制终止重读终态后返回 400，不得再 kill。

## 7. Process 用例详述

### PROC-FT-01 Windows 进程树 kill

**前置**：Windows 测试机。

**步骤**

1. 创建 powershell OP：父进程启动子进程，子进程循环写 heartbeat。
2. 启动 Run，等待 heartbeat 增长。
3. 读取注册文件，记录 PID/PGID/identity。
4. 强制终止。
5. 断言父/子进程不存在，heartbeat 停止。

**期望**

- `taskkill /T /F` 覆盖包装脚本与子进程。
- 无残留 powershell 子进程。
- 执行器收尾后注册文件删除。

### PROC-FT-02 Linux 进程组 kill

**前置**：Linux 测试机。

**步骤**

1. 创建 bash OP：父进程启动子进程，子进程循环写 heartbeat。
2. 启动 Run，等待 heartbeat 增长。
3. 强制终止。
4. 断言 `kill -0 <pid>` 失败，进程组不存在，heartbeat 停止。

**期望**

- 负 PGID kill 覆盖孙进程。
- 无残留 bash/sleep 进程。
- 执行器收尾后注册文件删除。

### PROC-FT-03 PID 复用不误杀

**步骤**

1. 启动一个与本应用无关的长生命周期进程（如 sleep/长跑 powershell），记录 PID。
2. 构造注册文件：PID 指向该进程，identity 写错误值；Linux 场景可另构造 identity 正确但 cmdline 不含 `execId` 的注册文件。
3. 调用 `process::kill_tree` 或启动恢复。
4. 断言该无关进程仍存活。

**期望**

- 身份不匹配时不 kill。
- 原进程被判定为已退出（`AlreadyExited`），对应 step 可按已退出收敛。
- 注册文件被删除或记日志。
- 不出现误杀。

### PROC-FT-04 注册文件缺失

**步骤**

1. 启动长 OP，等待 running。
2. 删除对应注册文件。
3. 发起强制终止。
4. 等待 500ms 重读窗口。

**期望**

- 返回 `409 FORCE_TERMINATE_FAILED`，原因是 `PROCESS_NOT_FOUND`。
- 不把 step/Run 假落 `cancelled`。
- 用户可重试。

### PROC-FT-05 探测错误不误杀

**步骤**

1. 注册一个存活测试进程，identity 正常。
2. 通过测试注入让 `probe_identity` 返回 `Error`（模拟 `OpenProcess` 权限失败或 `/proc` 读取失败）。
3. 调用 `process::kill_tree`。
4. 再以同一注册文件执行启动扫描。

**期望**

- `kill_tree` 返回 `Failed("PROBE_FAILED")`，测试进程仍存活。
- 启动扫描保留注册文件并记日志，不 kill。
- 探测错误不得被当作 `Missing`。
- 本用例是进程模块单测；API 层的 409 失败语义由 API-FT-07 的空 identity 场景覆盖，不要求把故障注入带进独立 daemon。

## 8. 启动恢复用例详述

### START-FT-01 重启收敛 running/terminating

**步骤**

1. 准备数据库：
   - Run R1 `running`，step S1 `running`、S2 `waiting`；
   - Run R2 `terminating`，step S3 `running`；
   - 写入对应 `.ai_auto_proc` 文件（可指向存活测试进程）。
2. 启动 daemon。
3. 等待 HTTP 可用。
4. 查询 R1/R2 与 step。

**期望**

- R1/R2 均 `cancelled`、`terminated_by='cancelled'`。
- S1/S3 `cancelled`、`error='服务重启自动终止'`。
- S2 `cancelled`、error 为空。
- 注册文件被清理。
- 启动日志有 `[recover]` 汇总。

### START-FT-02 遗留 waiting 不取消

**步骤**

1. 数据库准备 Run R3 `waiting`，step S4 `waiting`；设置未来 `scheduled_at` 或暂停 Scheduler，避免启动后被立即调度。
2. 启动 daemon。
3. 查询 R3。

**期望**

- R3 仍 `waiting`。
- S4 仍 `waiting`，error 为空。
- 后续可被 Scheduler 正常调度。

### START-FT-03 kill 失败不阻塞启动

**步骤**

1. 写入 `identity` 为空（`IDENTITY_UNKNOWN`）或注入探测错误（`PROBE_FAILED`）的注册文件。
2. 数据库准备 running Run。
3. 启动 daemon。

**期望**

- 服务正常监听端口。
- Run 仍被收敛为 `cancelled`。
- 日志记录 identity/探测失败，注册文件按规则保留或删除。
- 不因单进程失败退出。

## 9. 回归用例

### REG-FT-01 普通终止行为不变

- Workflow 普通终止：先 `terminating`，在跑 OP 自然收敛后 `cancelled`。
- target=OP 且 step running：`409 RUN_NOT_TERMINABLE`。
- waiting：直接 `cancelled`。
- `terminating` 重复提交：幂等 200。
- 不写 `error='强制终止'`，不删进程注册。

### REG-FT-02 重跑/重试/can-retry

- 强制终止后的 Run 不支持重试，只能重跑（沿用现有规则）。
- 普通终止后的 can-retry 规则不变。
- 重跑生成新 Run，不复制 `error='强制终止'`。
- 既有运行历史筛选、分页、导出不受影响。

### REG-FT-03 短任务正常完成且注册文件清理

**步骤**

1. 创建一个立即结束的 bash/powershell OP（如输出固定文本）。
2. 启动 Run，等待终态。
3. 检查 `.ai_auto_proc` 目录与 Run/step。

**期望**

- Run `success`，step `success`。
- 不因 identity 探测失败变 failed（注册文件写入失败按设计走 failed，不在本用例构造）。
- 对应注册文件已删除；目录中无残留。
- workspace 下本次 `.main-*` / `.origin-*` 已删除。
- 日志无 `[process] register failed`。

### REG-FT-04 正常执行清理 `.main/.origin`

**步骤**

1. 分别用 bash/powershell/python/prompt 各启动一个立即结束的 OP，workspace 固定到临时目录。
2. 执行前记录 workspace 文件列表；执行结束后再次检查。
3. 构造 `ensure_result_dir` 失败（如结果目录路径被占用）再执行一次。

**期望**

- 四种客户端正常完成后，均无本次 `execId` 的 `.main-*` / `.origin-*`。
- `ensure_result_dir` 失败时，`.origin` 和 `.main` 也不残留。
- 用户原有同名模式之外的 `.main-*` 文件不被误删。
- 步骤状态和输出与改动前一致。

## 10. 通过标准

1. 新增 UI/API/Engine/Process/Startup 用例全部通过。
2. 既有 `tests/ui` 全量通过；既有 Rust 测试全量通过；长耗时 ignored 保持 ignored。
3. Windows 与 Linux 至少各跑一次进程树/进程组 kill 用例（可在对应 CI/本地环境）。
4. 手工验收：
   - 终止弹窗布局符合 `[强制终止] ... [确认终止] [取消]`；
   - `YES` 校验符合严格匹配；
   - 强制终止后进程消失、Run/step 状态正确；
   - 被 kill 的步骤仍能看到已产生的 stdout/stderr，末尾为“强制终止”；
   - workspace 下本次 `.main-*` / `.origin-*` 与结果目录已清理；失败 step 的结果目录与输出保留；
   - 服务重启后遗留 Run 自动取消。
5. 文档与代码一致：接口字段、错误码、状态口径、按钮文案无冲突。
6. 文件格式：`.md/.rs/.py` UTF-8 无 BOM + LF；`.ps1` CRLF + BOM；单函数不超过 120 行。
7. 不产生自动 `git commit/push`。

## 11. 追溯矩阵

| 验收 | 用例 |
| --- | --- |
| 1 | UI-FT-01 |
| 2 | UI-FT-02、UI-FT-05 |
| 3 | UI-FT-03、UI-FT-08、UI-FT-09 |
| 4 | UI-FT-04、API-FT-01、API-FT-02 |
| 5 | UI-FT-06、API-FT-03 |
| 6 | API-FT-03、API-FT-05 |
| 7 | UI-FT-08、API-FT-03、API-FT-05 |
| 8 | API-FT-05 |
| 9 | UI-FT-07、API-FT-06 |
| 10 | API-FT-07、API-FT-08、API-FT-09 |
| 11 | ENG-FT-01、ENG-FT-02、ENG-FT-04 |
| 12 | ENG-FT-03 |
| 13 | START-FT-01 |
| 14 | START-FT-02 |
| 15 | PROC-FT-03、PROC-FT-05、START-FT-01、START-FT-03 |
| 16 | PROC-FT-01、PROC-FT-02 |
| 17 | UI-FT-01、UI-FT-06、UI-FT-07、UI-FT-09 |
| 18 | API-FT-10、REG-FT-01、REG-FT-02、REG-FT-03 |
| 19 | API-FT-03、API-FT-05、API-FT-11 |
| 20 | API-FT-03、API-FT-05、API-FT-12、REG-FT-04 |
| 21 | REG-FT-04 |

## 补充（2026-12-09）

本节为增量索引；用例已并入前文，不重复正文。

- [新增] API-FT-11：强制终止保留已产生 stdout/stderr。
- [新增] API-FT-12：强制终止清理 `.main/.origin`，失败 step 保留。
- [新增] REG-FT-04：正常执行清理 `.main/.origin`，含 `ensure_result_dir` 失败路径。
- [新增] API-FT-03/05/07、ENG-FT-01/04 增量断言：部分输出回写与结果目录清理时机。

## 补充（2026-12-14）

- [新增] UI-FT-01（代码用例 `tests/ui/test_exec.py::test_tc_x6_detail_terminate_button_clears_on_terminal`）：OP 执行详情 running 时渲染「终止」，自动刷新到终态后按钮清空、状态徽标更新；Workflow 执行详情同法验证「终止」消失并切换为终态动作（重试/重跑）。设计见 `design.md` 补充（2026-12-14）。
- [新增] 回归口径：`test_exec.py + test_runs.py + test_history.py + test_force_terminate.py` 45/45 通过。
- [修订·二次 2026-12-14] UI-FT-01 扩展（原子级口径）：wf 链 `start → A(sleep 3) → B(sleep 3) → end`，A 运行中点入其原子详情（终止按钮存在）→ A 完成、wf run 因 B 仍在跑保持 `running` → 原子详情终止按钮消失、状态徽标更新为成功；即终止按钮跟随**当前查看执行记录的状态**，不随 Run 级快照残留。回归 `test_exec.py + test_runs.py + test_history.py + test_force_terminate.py + test_clipboard.py` 48/48 通过。设计见 `design.md` 修订二（2026-12-14）。

待确认：无。
