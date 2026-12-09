# 强制终止运行 —— 用例

## 1. 参与者

| 参与者 | 职责 |
| --- | --- |
| 用户 | 在运行历史列表或详情中发起普通终止/强制终止，输入 `YES` 二次确认 |
| 浏览器 UI | 展示弹窗、校验输入、发送 `force` 请求、刷新列表/详情 |
| API `run_terminate` | 解析请求体、分支处理、返回成功/失败 |
| Engine | 停止派发、抑制迟到回调、维护 `force_pending` 与派发闸门 |
| Executor | 启动 OP 子进程、写进程注册、超时/结束时清理注册 |
| Process Registry | 持久化 PID/PGID/identity，供强制终止和启动恢复读取 |
| OS | 提供进程树/进程组 kill 能力 |
| Repo | 事务更新 step/Run 状态，提供条件更新 |
| 启动恢复 | 服务启动时清理遗留进程并收敛 `running/terminating` Run |

## 2. 用例总览

| 编号 | 用例 | 主 actor | 关联验收 |
| --- | --- | --- | --- |
| UC-FT-01 | 普通终止弹窗布局与入口 | 用户 | 1、17 |
| UC-FT-02 | 强制终止二次确认 | 用户 | 2、3 |
| UC-FT-03 | target=OP 且 step running 强制终止 | 用户 | 5、6、7 |
| UC-FT-04 | Workflow 多并行 OP 强制终止 | 用户 | 8 |
| UC-FT-05 | `terminating` 升级为强制终止 | 用户 | 9 |
| UC-FT-06 | 强制终止失败与重试 | 用户 | 10 |
| UC-FT-07 | 迟到回调抑制与停止派发 | Engine | 11、12 |
| UC-FT-08 | 服务重启自动终止 | 启动恢复 | 13、15 |
| UC-FT-09 | 遗留 waiting Run 不自动取消 | 启动恢复 | 14 |
| UC-FT-10 | 普通终止回归与默认 `force=false` | 用户/API | 4、18 |
| UC-FT-11 | 并发强制终止/重复点击 | 用户/API | 10、17 |
| UC-FT-12 | 强制终止失败后的页面状态 | 用户 | 3、10 |
| UC-FT-13 | 强制终止保留部分输出并清理 workspace 临时文件 | 用户/API | 6、19、20、21 |

## 3. 用例详述

### UC-FT-01 普通终止弹窗布局与入口

**前置**

- Run `status='running'`。
- 用户位于运行历史列表或 Run 详情。

**主流程**

1. 用户点击“终止”。
2. UI 调用 `openTerminate(runId)`，记录 `currentActionRunId`。
3. UI 打开 `#terminateModal`，正文展示 Run 名称与普通终止后果。
4. 底部展示：
   - 左侧：红色实心“强制终止”；
   - 右侧：中性“确认终止”在前，“取消”在后。
5. 用户点击“取消”，关闭弹窗，不发送请求。

**异常**

- Run 已终态：列表/详情不显示终止入口；若弹窗已打开，提交时后端返回 `400 VALIDATION_ERROR`。
- target=OP 且 step running：仍允许打开弹窗，但“确认终止”置灰并提示“OP 正在运行，请使用强制终止”。

**后置**

- 弹窗关闭，页面状态不变。
- 不产生任何 API 请求。

**关联验收**：1、17。

---

### UC-FT-02 强制终止二次确认

**前置**

- 已打开普通终止弹窗，或 Run `status='terminating'` 且用户直接点击“强制终止”。

**主流程**

1. 用户点击“强制终止”。
2. UI 调用 `openForceTerminate(runId)`：
   - 设置 `currentActionRunId`；
   - 清空 `#forceConfirmInput`；
   - 禁用 `#forceConfirmBtn`；
   - 打开 `#forceTerminateModal`。
3. 若从普通弹窗进入，普通弹窗保持打开；二次确认弹窗叠在其上。
4. 用户输入 `YES`。
5. `syncForceConfirm()` 在每次 `input` 时执行：
   - `input.value.trim() === 'YES'` → 启用确认按钮；
   - 其它值 → 保持禁用。
6. 用户点击“确认强制终止”。
7. UI 发送 `POST /api/runs/{runId}/terminate`，body `{"force":true}`。

**异常/边界**

- 输入 `yes`、`Yes`、`Y E S`、`YES `（首尾空格允许，trim 后等于 `YES` 可提交）、空值、拼写错误：确认按钮不可用。
- 粘贴内容同样按 trim 后严格匹配。
- 用户点击“取消”：关闭二次确认，不发送请求；若普通弹窗仍在，回到普通弹窗。
- 请求进行中：确认/取消按钮禁用，按钮文案“终止中…”，防止重复提交。

**后置**

- 成功：关闭强制确认弹窗与仍打开的普通弹窗；若在详情发起，退出详情；刷新列表。
- 失败：保留当前页面，提示后端错误，刷新列表状态。

**关联验收**：2、3。

---

### UC-FT-03 target=OP 且 step running 强制终止

**前置**

- Run `target.kind='op'`，其唯一步骤 `status='running'`。
- 该步骤已有进程注册文件，进程存活且身份可验证。

**主流程**

1. 用户打开终止弹窗；普通“确认终止”置灰。
2. 用户点击“强制终止”，输入 `YES` 并确认。
3. API 解析 `force=true`，绕过 `409 RUN_NOT_TERMINABLE`。
4. `begin_force` 占位 `force_inflight`；获取 `dispatch_gate` 写锁，重读 Run 为 active 后 `arm_force`。
5. 取消全部 waiting step（本场景通常无）。
6. 查询 running step，读取注册文件，校验 PID/PGID/identity（Linux 另校验 cmdline）。
7. kill 进程树/进程组，等待进程退出。
8. 读取该 step 结果目录中已产生的 stdout/stderr，组装为 `CancelOutput`。
9. `cancel_run_immediately(runId, "强制终止", outputs)`：
   - step `status='cancelled'`、`raw_output=kill 前 stdout`、`error=kill 前 stderr + "\n强制终止"`（无 stderr 时仅“强制终止”）；
   - Run `status='cancelled'`、`terminated_by='cancelled'`。
10. 写库成功后清理本次结果目录；`.main-*` / `.origin-*` 由执行器返回时清理，或由强制终止处理器按 `execId` 幂等清理。
11. 返回 `200 {"ok":true}`。

**异常**

- 普通终止仍返回 `409 RUN_NOT_TERMINABLE`。
- 进程已退出：视为成功，仍落 `cancelled`，并尽量回读结果目录已有输出。
- 注册文件缺失且 500ms 后仍缺失：返回 `FORCE_TERMINATE_FAILED`，Run 保持 `running`，step 不假取消，`.main/.origin` 保留。
- kill 失败：已 kill 的 step 可落 `cancelled`；本场景只有一个 step，失败则不落 Run 终态，文件不清理。

**后置**

- Run 不再计入 `running/terminating` 并发数量。
- Engine 迟到的完成结果不覆盖 `cancelled`，也不清空已回写的 `raw_output` 或 `error`。
- 步骤详情可看到被 kill 前的输出与末尾的“强制终止”。

**关联验收**：5、6、7、10、11、12、19、20。

---

### UC-FT-04 Workflow 多并行 OP 强制终止

**前置**

- Run `target.kind='workflow'`，同一轮有多个 running step。
- 每个 running step 均有可验证的进程注册。

**主流程**

1. 用户确认强制终止。
2. API 取消全部 waiting step。
3. 并行读取所有 running step 的注册文件。
4. 并行 kill 每个进程树/进程组，单进程等待上限 3 秒。
5. 全部成功：
   - 每个原 running step 落 `cancelled`，分别回写自己的 stdout/stderr，`error` 末尾为“强制终止”；
   - waiting step 落 `cancelled`、error 为空；
   - Run 立即落 `cancelled`，不进入 `terminating`。
6. 写库成功后清理成功 step 的结果目录；`.main-*` / `.origin-*` 由执行器返回时或强制终止处理器按 `execId` 幂等清理。
7. 返回 200。

**异常**

- 任一进程 kill 失败：
  - 成功 kill 的 step 先落 `cancelled` 并回写部分输出，清理对应结果目录与 `.main/.origin`；
  - 失败 step 仍 running 时，输出与 `.main/.origin` 保留；
  - waiting 已取消，不恢复；
  - Run `running → terminating`；
  - 返回 `409 FORCE_TERMINATE_FAILED`，带 `failedSteps`。
- 失败后 Engine 只退出，不落终态；用户可再次强制终止，只处理仍 running 的 step。

**后置**

- 全部成功时，Workflow 不等待自然结束。
- 部分失败时，Run 保持 `terminating`，可重试。

**关联验收**：8、10、11、12、19、20。

---

### UC-FT-05 `terminating` 升级为强制终止

**前置**

- Run 已由普通终止进入 `terminating`，仍有 running OP。
- 列表/详情显示红色“强制终止”。

**主流程**

1. 用户点击“强制终止”，直接打开二次确认，不经过普通弹窗。
2. 输入 `YES`，确认。
3. API 在 `terminating` 幂等判断之前处理 `force=true`。
4. 取消仍 waiting 的 step（通常已取消）。
5. kill 剩余 running OP。
6. 全部成功：Run `terminating → cancelled`；running step 回写部分输出，`error` 末尾为“强制终止”；写库成功后清理结果目录，`.main/.origin` 由执行器或强制终止处理器按 execId 幂等清理。
7. 返回 200。

**异常**

- 无 running step：直接 `cancel_run_immediately`，Run 落 `cancelled`。
- kill 失败：Run 保持 `terminating`，返回 409，可重试。

**后置**

- 不再被现有 `terminating` 幂等 200 吞掉。
- 升级成功后不等待原普通终止的自然收敛。

**关联验收**：9、10。

---

### UC-FT-06 强制终止失败与重试

**前置**

- Run 有至少一个 running step。
- 其中一个进程因权限/身份/超时无法确认退出。

**主流程**

1. 用户发起强制终止。
2. waiting 被取消。
3. 逐个 kill；成功列表 `S`，失败列表 `F`。
4. 读取 `S` 的结果目录 stdout/stderr，组装 `outputs`。
5. API 对 `S` 调 `cancel_steps`，回写 `raw_output` 和 `error`（末尾“强制终止”）。
6. 写库成功后清理 `S` 的结果目录；`.main-*` / `.origin-*` 由执行器返回时或强制终止处理器按 `execId` 幂等清理；`F` 的文件与输出保留。
7. target=Workflow：`set_run_terminating_if_running`；target=OP：保持 `running`。
8. 返回 `409 FORCE_TERMINATE_FAILED`，`details.failedSteps` 带 `stepId/opName/reason`。
9. 用户再次点击“强制终止”，输入 `YES`。
10. 第二次只查询仍 `running` 的 step，跳过已 `cancelled` 的 `S`。
11. 全部剩余进程确认退出后，`cancel_run_immediately` 落 Run `cancelled`，并清理剩余 step 文件。

**异常**

- 第二次仍失败：重复上述部分收敛，不假收敛。
- 普通终止在 `force_pending` 期间被拒绝（409），引导用户重试强制终止。
- 注册文件仍存在且进程在两次重试之间自然退出：第二次视为 `AlreadyExited`，可成功收敛。
- 注册文件已缺失且无法补齐：不把自然退出当作可验证成功，改由服务重启后的启动恢复收敛。

**后置**

- 已 kill 的 step 不重复写 error。
- 最终成功时 Run `cancelled`、`terminated_by='cancelled'`。

**关联验收**：10、11、12、19、20。

---

### UC-FT-07 迟到回调抑制与停止派发

**前置**

- 强制终止已成功落库。
- Executor/Engine 仍有未返回的完成结果。

**主流程**

1. 强制终止设置 `force_pending=true`。
2. Engine 的 `drive_op` / `run_node_once` 在 execute 返回后检查 `force_pending`：
   - 为真：直接返回，不调用 `finish_step`。
3. `spawn_run` / `drive_wf` 的终态写入经过 `engine_finalize`；`force_pending` 为真时跳过。
4. 数据库层 `finish_step` 只允许 `running → 终态`；返回 0 行视为已被强杀抢先取消，不再按 timeout/retry 派发；已 `cancelled` 的 step 不被覆盖。
5. `finalize_run` 只允许 `waiting/running/terminating → 终态`；已 `cancelled` 的 Run 不被覆盖。
6. 强制终止持 `dispatch_gate` 写锁期间，`drive_op` / `run_node_once` 无法插入或启动新 step，`engine_finalize` 也无法写终态；拿到读锁后再次检查 `cancel`。
7. Run 不再计入并发数量，后续 waiting Run 可调度。

**异常**

- 迟到的 `success/failed/timeout` 均被 `force_pending` 或 SQL 条件更新拦截。
- 强制终止失败时 `force_pending` 保持为真，Engine 仍不落终态；用户重试。

**后置**

- Step/Run 的 `cancelled`、`raw_output` 与 `error` 中的部分 stderr/“强制终止”不被清空或覆盖。
- 不再派发后继节点。

**关联验收**：11、12。

---

### UC-FT-08 服务重启自动终止

**前置**

- 上一次 daemon 异常退出，遗留 `.ai_auto_proc` 注册文件。
- 数据库存在 `running/terminating` Run。

**主流程**

1. 新进程启动，构造 `App`。
2. `engine::recover_stale_runs` 调用 `process::cleanup_startup`：
   - 扫描注册文件；
   - 校验 identity（Linux 另校验 cmdline）；
   - 对仍存活且可验证的进程 kill；
   - 已退出/身份不匹配的删除文件；
   - kill 失败只记日志。
3. 查询全部 `running/terminating` Run。
4. 每个 Run 调 `cancel_run_immediately(..., "服务重启自动终止", &HashMap::new())`：
   - 原 running step `cancelled` + `error='服务重启自动终止'`；
   - waiting step `cancelled`，error 为空；
   - Run `cancelled`、`terminated_by='cancelled'`。
5. 清理遗留 `.ai_auto_result-*` 结果目录；本次不读取结果目录回写部分输出，也不扫描 workspace `.main/.origin`。
6. 启动 Scheduler 与 HTTP。

**异常**

- 单个进程身份无法验证：不 kill，只收敛数据库并记日志。
- 单个进程 kill 失败：不阻塞启动，仍收敛 Run。
- 数据库事务失败：阻止启动，避免 active Run 继续占用并发名额。

**后置**

- 遗留 active Run 不再堵塞并发队列。
- 日志包含 `killed/already_exited/failed/runs_cancelled` 汇总。

**关联验收**：13、15。

---

### UC-FT-09 遗留 waiting Run 不自动取消

**前置**

- 数据库存在 `status='waiting'` 的 Run。
- 服务重启。

**主流程**

1. 启动恢复只查询 `running/terminating`。
2. `waiting` Run 不进入 `cancel_run_immediately`。
3. Scheduler 正常启动后，按原队列规则调度该 Run。

**异常**

- 该 Run 的 step 仍为 waiting；不写 `服务重启自动终止`。
- 若用户随后强制终止，按正常强制流程处理。

**后置**

- 遗留 waiting Run 状态不变，仍可正常执行。

**关联验收**：14。

---

### UC-FT-10 普通终止回归与默认 `force=false`

**前置**

- Run `status='running'` 或 `waiting`。

**主流程**

1. UI 普通终止不发送请求体。
2. API 将无 body 解析为 `force=false`。
3. 执行现有普通终止逻辑：
   - waiting：`finalize_run(cancelled)`；
   - running：`app.cancel("user")`，按 `terminate_via_terminating` 决定是否进入 `terminating`；
   - target=OP 且 step running：`409 RUN_NOT_TERMINABLE`；
   - `terminating` 重复提交：幂等 200。
4. 不 kill 在跑 OP。

**异常**

- 请求体 `{"force":false}` 与无 body 等价。
- `{"force":"true"}` 返回 `400 VALIDATION_ERROR`。
- 终态 Run 返回现有 `400 VALIDATION_ERROR`。

**后置**

- 普通终止行为与当前完全一致。
- 不写 `error='强制终止'`，不删除进程注册。

**关联验收**：4、18。

---

### UC-FT-11 并发强制终止/重复点击

**前置**

- 同一 Run 已有一个强制终止请求在处理中。

**主流程**

1. 第二个请求到达。
2. `begin_force` 原子占位失败（`force_inflight` 已包含该 Run）。
3. 返回 `409 FORCE_TERMINATE_IN_PROGRESS`；只有第一个请求继续。
4. 第一个请求完成后释放 `force_inflight`。

**异常**

- UI 重复点击：请求期间按钮禁用，通常不会发出第二个请求。
- 普通终止与强制终止并发：普通终止检查 `force_inflight/force_pending`，返回 409。
- 强制终止成功后，后续普通终止因 Run 终态返回 400。

**后置**

- 不会出现两个强杀流程同时操作同一 Run。

**关联验收**：10、17。

---

### UC-FT-12 强制终止失败后的页面状态

**前置**

- 用户已提交强制终止，后端返回 `409 FORCE_TERMINATE_FAILED`。

**主流程**

1. UI 收到错误对象。
2. `alert(errorText(res))` 展示后端 message。
3. `refreshRuns()` 刷新列表。
4. 关闭 `#forceTerminateModal`；从普通弹窗进入时保留 `#terminateModal`；不调用 `closeView()`，不关闭详情。
5. 用户可再次打开强制确认重试。

**异常**

- 错误响应缺少 `details`：仍按 `error.message` 展示。
- 刷新列表失败：保持当前页面，不把失败当成功。

**后置**

- 页面状态以后端刷新结果为准。
- 不出现“失败但 Run 显示 cancelled”的 UI 误导。

**关联验收**：3、10、17。

---

### UC-FT-13 强制终止保留部分输出并清理 workspace 临时文件

**前置**

- 一个或多个 running step 已经向 stdout/stderr 输出过内容。
- workspace 下存在本次 `.main-<execId>-*`；prompt 模式另有 `.origin-<execId>-*`。
- 结果目录位于 `<runDir>/.ai_auto_result-<execId>/`。

**主流程**

1. 用户发起强制终止，kill 确认进程退出。
2. API 读取每个成功 step 的结果目录 `stdout` / `stderr`。
3. 组装 `CancelOutput`：`raw_output=stdout`，`error=stderr.trim_end()` 非空时追加 `\n强制终止`，否则 `error='强制终止'`。
4. `cancel_run_immediately` / `cancel_steps` 写库，step 置 `cancelled` 并写入 `raw_output`、`error`。
5. 写库成功后清理结果目录；本次 `execId` 的 `.main-*` / `.origin-*` 由执行器返回时或强制终止处理器按前缀幂等清理；Engine 在 `force_pending` 或 `finish_step=0` 时不提前清理结果目录。
6. 返回 200 或部分失败的 409。
7. 用户打开步骤详情，看到 kill 前 stdout、stderr 和末尾“强制终止”。

**异常**

- stdout/stderr 文件缺失或读取失败：按空串处理，`error` 仍写“强制终止”；不把读取失败当作 kill 失败。
- 写库失败：返回 500，不清理结果目录，保留文件供重试重新读取；`.main/.origin` 不因强制终止流程主动删除。
- 清理失败：只记日志，step/Run 仍保持 `cancelled`，不因清理失败回滚。
- kill 失败的 step：不读取为最终结果、不清理文件，保持 `running` 供下一次重试。

**后置**

- 被 kill 的步骤不再显示“无输出”。
- 成功 step 的本次 workspace 临时文件与结果目录被清理；失败 step 的结果目录与输出保留。
- 正常执行路径仍由 `execute` 清理 `.main/.origin`，Engine / client_test 清理结果目录；服务启动不扫描 workspace 历史残留。

**关联验收**：6、19、20、21。

## 4. 状态关系

### 4.1 Run 状态

```text
waiting ──普通终止──> cancelled
waiting ──强制终止──> cancelled

running ──普通终止(Workflow 有在跑 OP)──> terminating ──自然收敛──> cancelled
running ──普通终止(无在跑 OP / 单 OP waiting)──> cancelled
running ──普通终止(target=OP 且 step running)──> running（409 RUN_NOT_TERMINABLE）
running ──强制终止成功──> cancelled
running ──强制终止失败(target=Workflow)──> terminating
running ──强制终止失败(target=OP)──> running

terminating ──强制终止成功──> cancelled
terminating ──强制终止失败──> terminating

running/terminating ──服务重启恢复──> cancelled
waiting ──服务重启恢复──> waiting（不变）
```

### 4.2 Step 状态

```text
waiting ──普通终止/强制终止──> cancelled（error 为空）
running ──手工强杀成功──> cancelled（raw_output=部分 stdout；error=部分 stderr + “强制终止”）
running ──强制终止失败──> running（输出与 .main/.origin 保留，可重试）
running ──服务重启自动终止──> cancelled（error='服务重启自动终止'；不回写部分输出）
running ──普通完成/失败/超时──> success/failed/timeout
cancelled/success/failed/timeout ──迟到回调──> 不变
```

## 补充（2026-12-09）

本节为增量索引；流程已并入前文，不重复正文。

- [新增] UC-FT-13：强制终止保留部分输出并清理 workspace 临时文件。
- [新增] UC-FT-03/04/05/06 增量：kill 确认后读取 stdout/stderr，写库后清理结果目录，失败 step 保留文件。
- [新增] UC-FT-08 增量：启动恢复不读取结果目录、不回写部分输出、不扫描 workspace。

待确认：无。
