# 强制终止运行 —— 任务清单

## 1. 里程碑

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 进程注册与 kill | 能登记、识别、终止 OP 进程树，并清理本次临时文件 | `src/process.rs`、executor 改造 | 注册/超时 kill/启动扫描/临时文件单测通过 |
| M2 Repo 条件更新 | 迟到回调不覆盖，强制收敛可事务化 | repo 新增/改造函数 | 条件更新与取消事务（含部分输出）单测通过 |
| M3 Engine 闸门 | 强杀后不派发、不写终态、不抢清结果目录 | `LiveRun` 闸门、Engine 分支 | Engine 单测/集成用例通过 |
| M4 API force 分支 | `force` 参数、部分输出回写、失败响应可用 | `run_terminate` 改造 | API 集成用例通过 |
| M5 启动恢复 | 重启遗留 Run 自动收敛 | `recover_stale_runs` | 启动恢复集成用例通过 |
| M6 UI | 弹窗、按钮、YES 校验、入口状态 | `resource/ui/index.html` | Playwright UI 用例通过 |
| M7 回归与文档 | 全量回归、旧文档口径同步 | 测试、文档修订 | Rust/UI 全量通过，文档无冲突 |

## 2. 任务清单

### M1 进程注册与 kill

#### T1.1 新增 `process` 模块与平台依赖

- 描述：新增 `src/process.rs`，在 `src/main.rs` 声明 `mod process;`；`Cargo.toml` 增加 Unix 目标依赖 `libc`、Windows 目标依赖 `windows-sys`（`Win32_Foundation`、`Win32_System_Threading`）。
- 涉及文件：`src/process.rs`、`src/main.rs`、`Cargo.toml`、`Cargo.lock`。
- 产出物：可编译的空模块骨架与依赖。
- 完成判据：`cargo check` 通过；Windows 构建能使用 `OpenProcess/GetProcessTimes/CloseHandle`；Unix 构建能使用 `libc::kill`。
- 前置依赖：无。
- 回退：删除模块声明与依赖变更。

#### T1.2 实现进程注册文件与身份探测

- 描述：实现 `ProcMeta`、`ProbeResult`、`ProcGuard`、`KillOutcome`；注册文件写入/读取/删除；Linux `/proc` 身份、Windows `OpenProcess/GetProcessTimes` 身份；路径合法性校验；区分 `Missing/Found/Error`；实现 `kill_tree`（identity 校验 + 平台杀树）与 `kill_tree_unchecked`（注册失败窗口）。
- 涉及文件：`src/process.rs`。
- 产出物：`register/read_all/unregister/probe_identity/kill_tree_unchecked` 等函数。
- 完成判据：
  - 注册文件为 UTF-8 无 BOM 单行 JSON；
  - 临时文件 + rename 原子写入；写入失败清理临时文件；
  - 身份匹配/非空但不匹配/空 identity/进程不存在/探测错误五类单测通过；
  - `Error` 不被当作 `Missing`；Windows 句柄在成功/失败路径都释放；
  - 提供 `#[cfg(test)]` 的 `probe_identity` 故障注入点（仅测试编译），支持 PROC-FT-05 单测；release 不含注入分支；
  - `kill_tree` 在 identity 不匹配/空 identity/探测错误时不 kill；
  - `kill_tree_unchecked` 仅用于刚 spawn 的注册失败窗口；
  - 非法 `execId`（空、`.`/`..`、含 `/`/`\`/NUL）不产生路径穿越，合法 Unicode ID 不被误拒；
- 前置依赖：T1.1。
- 回退：注册文件目录可整体删除，不影响数据库。

#### T1.3 executor 抽取 `exec_id` 并在 spawn 后注册

- 描述：把重复的 `format!("{}_{}_{}_{}", ...)` 抽成 `pub fn exec_id(ids)`；spawn 成功后组装 `ProcMeta` 并注册；仅注册文件写入失败时用 `try_wait` 确认子进程仍在，再 `kill_tree_unchecked` 杀树、失败回退 `Child::kill()`，返回 failed；identity 探测失败写空 identity、不阻断执行。
- 涉及文件：`src/executor.rs`、`src/process.rs`。
- 产出物：执行器启动链路带进程注册。
- 完成判据：
  - 结果目录、main 文件、注册文件使用同一 `execId`；
  - 短任务正常完成，不因 identity 探测失败变 failed；
  - 注册文件写入失败时无残留子进程；
  - 空 identity 的 step 在强制终止时记 `IDENTITY_UNKNOWN`，不被误判为已退出。
- 前置依赖：T1.2。
- 回退：移除注册调用，保留原执行路径。

#### T1.4 重构 exec 等待并复用 kill 处理超时

- 描述：保留 `Child` 句柄，拆分 stdout/stderr 读取任务；`timeout(child.wait())`；超时调用 `process::kill_tree` 并有界等待；正常结束/失败/超时 kill 成功通过 `ProcGuard` 清理注册；超时 kill 失败调用 `ProcGuard::keep()` 保留注册供启动清理。
- 涉及文件：`src/executor.rs`、`src/process.rs`。
- 产出物：可控的超时与进程回收链路。
- 完成判据：
  - 身份可验证且超时时，父进程与子进程均退出；
  - 超时 kill 失败时注册文件保留；
  - 原 executor 输出解析、退出码、prompt 行为不变；
  - `cargo test` 中 executor 相关用例通过。
- 前置依赖：T1.2、T1.3。
- 回退：保留原 `wait_with_output` 分支，仅回退超时 kill；但不得进入 M4。

#### T1.5 实现启动扫描 `cleanup_startup`

- 描述：扫描 `.ai_auto_proc/*.json` 并清理 `*.json.tmp`；无效文件删除；身份可验证且存活则 kill，成功后删除文件；已退出/身份不匹配/空 identity 删除；探测错误或 kill 失败保留并记日志。
- 涉及文件：`src/process.rs`。
- 产出物：`StartupCleanup` 汇总与启动扫描函数。
- 完成判据：
  - 无效 JSON、identity 不匹配、空 identity、探测错误、进程存活、进程已退出六类单测通过；
  - 单个失败不 panic、不中断扫描。
- 前置依赖：T1.2。
- 回退：启动时不调用扫描，仅保留函数。

#### T1.6 executor 临时文件清理与部分输出 helper

- 描述：新增 `CapturedOutput`、`cleanup_exec_files(workspace, execId)`、`read_partial_output(root, ids)`、`compose_cancel_error(stderr, reason)`；`execute` 的正常结束、spawn 失败、PID 获取失败、结果目录创建失败、超时/异常路径统一调用 `cleanup_exec_files`；修复 `ensure_result_dir` 失败时 `.origin` 已写入但未清理的问题。
- 涉及文件：`src/executor.rs`、`src/tests/executor.rs`。
- 产出物：可复用的 workspace 临时文件清理函数与部分输出读取函数。
- 完成判据：
  - 正常完成、spawn 失败、PID 获取失败、结果目录创建失败都不残留 `.main-*` / `.origin-*`；
  - `cleanup_exec_files` 只删除指定 `execId` 前缀文件，不删除其它执行或用户文件；
  - `read_partial_output` 能读取已写入的 stdout/stderr，文件缺失按空串处理；
  - `compose_cancel_error` 在 stderr 为空时返回 `强制终止`，非空时以 `\n强制终止` 结尾；
  - 重复调用 `cleanup_exec_files` 幂等。
- 前置依赖：T1.3。
- 回退：保留 `remove_file` 旧路径，但强制终止清理和泄漏修复不得标记完成。

### M2 Repo 条件更新

#### T2.1 新增 `insert_step_if_run_active` 与 `start_step`

- 描述：`insert_step_if_run_active` 在事务内检查 Run 为 `waiting/running`，插入 step 并 `flip_run_running`；`start_step` 事务内先尝试 `flip_run_running`（已 running 则跳过），再条件更新 step `waiting → running` 且要求 Run 仍为 `waiting/running`，写 `started_at_ms`，返回是否命中。
- 涉及文件：`src/repo/run.rs`、`src/tests/repo/run.rs`。
- 产出物：Engine 可用的条件插入/启动函数。
- 完成判据：
  - 终态或 terminating Run 不再插入 step；
  - 非 waiting step 或 Run 为 terminating/cancelled 时 `start_step` 返回 false；
  - step 条件更新未命中时回滚，Run 的 waiting→running 翻转一并回滚；
  - 事务失败不留下半插入数据。
- 前置依赖：无。
- 回退：保留原 `insert_step/update_step_status`，但 M3 不使用。

#### T2.2 `finish_step` / `finalize_run` 条件更新

- 描述：`finish_step` 增加 `AND status='running'`；`finalize_run` 增加 `AND status IN ('waiting','running','terminating')`；两者返回受影响行数。
- 涉及文件：`src/repo/run.rs`、`src/tests/repo/run.rs`。
- 产出物：幂等终态写入。
- 完成判据：
  - 已 `cancelled` 的 step 不被 `success/failed/timeout` 覆盖；
  - 已 `cancelled` 的 Run 不被二次 `finalize_run` 覆盖；
  - 正常 running 写入仍成功。
- 前置依赖：无。
- 回退：恢复无条件 UPDATE；但必须保留 `force_pending` 闸门，且不得进入 M4。

#### T2.3 新增取消辅助函数

- 描述：`cancel_waiting_steps`、`cancel_steps`、`set_run_terminating_if_running`；统一 error、finished_at、duration 口径；`cancel_steps` / `cancel_run_immediately` 增加 `outputs: &HashMap<String, CancelOutput>`，按 record_id 回写 `raw_output` 和已拼接的 `error`。
- 涉及文件：`src/repo/run.rs`、`src/tests/repo/run.rs`。
- 产出物：强制终止成功/失败共用的取消函数，支持部分输出回写。
- 完成判据：
  - waiting 取消不写 error；
  - `cancel_steps` 只更新 running 且只写指定 record_id；
  - 有 `CancelOutput` 时写入对应 `raw_output/error`；无对应项时保留原 `raw_output` 并写默认 error；
  - Workflow Run 可从 running 置 terminating，OP Run 不置。
- 前置依赖：T2.1。
- 回退：删除新函数，强制分支不落地。

#### T2.4 `cancel_run_immediately` 事务与 `active_runs`

- 描述：实现单事务取消 waiting/running step 并落 Run `cancelled`（允许 `waiting/running/terminating` 入口）；Run 已终态则回滚返回 false；`active_runs` 查询 `running/terminating`。
- 涉及文件：`src/repo/run.rs`、`src/tests/repo/run.rs`。
- 产出物：手工强杀成功与启动恢复的唯一 Run 级收敛入口。
- 完成判据：
  - running step 写指定 error；
  - waiting step 写 cancelled、error 为空；
  - Run 写 `terminated_by='cancelled'`、清空 timeout 字段；
  - waiting Run 无 running step 时也可直接落 cancelled；
  - 已终态 Run 返回 false 且不修改 step。
- 前置依赖：T2.2、T2.3。
- 回退：改为逐条 UPDATE，但必须保持事务语义；否则不得进入 M5。

### M3 Engine 闸门

#### T3.1 `LiveRun` 增加强制终止状态与 App 方法

- 描述：`LiveRun` 增加 `force_pending`、`dispatch_gate`；`App` 增加 `force_inflight`；实现 `begin_force/arm_force/end_force/is_force_inflight/force_pending/forget_live_if_terminal`；更新测试 App 构造。
- 涉及文件：`src/engine.rs`、`src/tests/engine.rs`。
- 产出物：Engine 侧强制终止状态机。
- 完成判据：
  - `begin_force` 只占位 `force_inflight`，不置 pending/cancel；同一时刻第二次调用返回 false，失败重试时可再次成功；
  - `arm_force` 在持写锁后先置 `force_pending` 再置 `cancel`；已有 live 时复用同一 `Arc`，不重建；
  - `force_pending` 不会因 `end_force` 清除；`end_force` 只移除 inflight；
  - `cargo test` 中原 Engine 用例通过。
- 前置依赖：T1.1。
- 回退：保留原 `LiveRun`，强制分支不接入。

#### T3.2 `spawn_run` 强制终止前置判断与 live 保留

- 描述：启动前若 `force_pending` 直接返回；若普通 cancel 仍按原逻辑经 `engine_finalize` 落 cancelled；`drive_*` 返回后按 Run 终态/`force_pending` 决定是否移除 live。
- 涉及文件：`src/engine.rs`。
- 产出物：强制终止接管时 Engine 不抢写终态。
- 完成判据：
  - 强制终止先于 Engine 启动时，Run 不会被 Engine 抢先落 cancelled；
  - 强制失败后 live 保留，重试可复用；
  - 普通终止/正常完成仍移除 live。
- 前置依赖：T3.1。
- 回退：恢复原有移除逻辑；强制失败后需额外内存锁，不得直接进入 M4。

#### T3.3 `drive_op` 使用条件启动与强制跳过

- 描述：`drive_op` 获取 `dispatch_gate.read` 并在锁内二次检查 cancel/force，改用 `start_step`（同时翻转 Run）后再 execute；`start_step=false` 直接返回；execute 返回后重新获取读锁，锁内检查 `force_pending`、写 `finish_step`；pending 或 0 行时不清理结果目录，保留给强制终止处理器读取输出，正常路径才清理；新增 async `engine_finalize` helper（内部获取 `dispatch_gate.read`、检查 `force_pending` 后写终态），所有终态写入走该 helper。
- 涉及文件：`src/engine.rs`。
- 产出物：单 OP Run 的强制终止安全路径。
- 完成判据：
  - 强杀后 `drive_op` 不覆盖 step/Run，且不提前清理本次结果目录；
  - 未绑定 Client、OP 不存在等原有失败分支仍正常，但终态写入走 `engine_finalize`；
  - 普通成功/失败/超时行为不变，正常路径仍清理结果目录。
- 前置依赖：T2.1、T3.1。
- 回退：保留原 `update_step_status` 与直接 finalize；强制分支不得上线。

#### T3.4 `run_node_once` 派发闸门与条件插入/启动

- 描述：循环开头检查 cancel；获取 `dispatch_gate.read`；拿到读锁后二次检查；`insert_step_if_run_active` 插入；`start_step` 启动；释放读锁后 execute；execute 返回后重新获取读锁，锁内检查 `force_pending`、写 `finish_step`；pending 或 0 行时不清理结果目录并返回 cancelled，不继续 timeout/retry。
- 涉及文件：`src/engine.rs`。
- 产出物：Workflow 节点级防强杀后启动。
- 完成判据：
  - 强杀期间不产生新的 running step；
  - pending 或 0 行时结果目录保留给强制终止处理器，不提前删除；
  - 终态或 terminating Run 不再插入 step；
  - 原有 retry/activation/loopcap 行为不变。
- 前置依赖：T2.1、T3.1。
- 回退：恢复原 `insert_step` + `update_step_status`；强制分支不得上线。

#### T3.5 `drive_wf` 统一终态入口

- 描述：复用 T3.3 的 `engine_finalize`（含 `dispatch_gate.read` 与 `force_pending` 检查）；`drive_wf` 的 cancel 分支、ready 为空分支、timeout 分支及 `wf_by_id` 缺失早退全部经过该 helper；强杀后只退出不落终态。
- 涉及文件：`src/engine.rs`。
- 产出物：Workflow 级迟到回调抑制。
- 完成判据：
  - 强杀成功后不再写 success/failed/timeout；
  - 普通终止/超时仍按原逻辑收敛；
  - 原有 Workflow 测试通过。
- 前置依赖：T3.2-T3.4。
- 回退：恢复各分支直接 `finalize_run`；强制分支不得上线。

### M4 API force 分支

#### T4.1 解析可选 `force` 请求体

- 描述：`run_terminate` 改为 `Option<Json<Value>>`；无 body/空对象/`force:false` 为 false；`force` 非布尔返回 400；body 非对象返回 400。
- 涉及文件：`src/api/run.rs`。
- 产出物：统一的 `parse_force` helper。
- 完成判据：
  - 无 body、`{}`、`{"force":false}` 走普通终止；
  - `{"force":"true"}`、`{"force":1}`、`{"force":null}`、`[]` 返回 400；
  - 成功响应仍为 `{"ok":true}`。
- 前置依赖：无。
- 回退：恢复无 body 签名。

#### T4.2 实现 `force_terminate` 编排

- 描述：`begin_force` 占位 `force_inflight` → 获取 `dispatch_gate.write` → 重读 Run → `arm_force`（置 pending/cancel）→ 取消 waiting → 查询 running → 读取注册并并行 kill → 对每个成功 kill 的 step 读取结果目录 stdout/stderr，组装 `outputs: HashMap<record_id, CancelOutput>` → 全部成功 `cancel_run_immediately(..., outputs)` / 失败 `cancel_steps(成功列表, ..., outputs)`；写库成功后调用 `cleanup_result_dir(ids)` + `cleanup_exec_files(workspace, execId)`，失败 step 不清理；`cancel_run_immediately` 返回 false 时按“已 cancelled 幂等 200 / 其它终态 409 RUN_ALREADY_TERMINAL”处理；成功后移除 live。
- 涉及文件：`src/api/run.rs`、`src/process.rs`、`src/executor.rs`。
- 产出物：强制终止主流程，含部分输出回写与临时文件清理。
- 完成判据：
  - target=OP running 绕过 409；
  - Workflow 多并行 OP 全部 kill；
  - 成功 Run/step 口径正确，step `raw_output` 保留 kill 前 stdout，`error` 末尾为“强制终止”；
  - 失败 Run 不落 cancelled，失败 step 保持 running，结果目录与输出保留，强制终止不清理其 `.main/.origin`；
  - 写库成功后才清理成功 step 的 result_dir；`.main/.origin` 由执行器或强制终止处理器按 execId 幂等清理，写库失败不清理结果目录；
  - 数据库写入错误返回 500，不假报 200；已 kill 但未落库的 step 可由重试/启动恢复收敛；
  - `cancel_run_immediately=false` 的幂等/冲突分支有 repo 单测覆盖；
  - 终态、幂等成功与冲突分支均按需 `forget_live_if_terminal`，不遗留 live；仅本次 `begin_force` 成功才 `end_force`，`begin_force` 失败的请求不得误删并发请求的 inflight。
- 前置依赖：T1.4、T1.6、T2.4、T3.5。
- 回退：保留普通终止分支，强制分支返回 501/不启用不得上线；不得用假取消替代。

#### T4.3 普通终止与强制终止互斥

- 描述：普通分支先检查 `force_inflight` 与 `force_pending`；命中返回 409；终态/terminating/OP running 分支保持原顺序。
- 涉及文件：`src/api/run.rs`。
- 产出物：并发保护。
- 完成判据：
  - 强杀进行中普通终止返回 409；
  - 强杀失败后普通终止仍返回 409，引导重试强制；
  - 正常普通终止行为不变。
- 前置依赖：T4.2、T3.1。
- 回退：移除互斥检查，但必须保证 UI 不提供普通终止入口；不得进入 M4 完成。

#### T4.4 强制失败错误响应

- 描述：返回 `409 FORCE_TERMINATE_FAILED`，`details.failedSteps` 含 `stepId/opName/reason`；message 含失败数量与首个原因；并发返回 `409 FORCE_TERMINATE_IN_PROGRESS`。
- 涉及文件：`src/api/run.rs`、`src/api/utils.rs`（如需要 details helper）。
- 产出物：稳定错误契约。
- 完成判据：
  - 响应结构符合 `error.code/message/details`；
  - 前端 `errorText` 可直接展示 message；
  - 不破坏其它接口错误结构。
- 前置依赖：T4.2。
- 回退：返回普通 `err`，但 `details` 需求不得标记完成。

### M5 启动恢复

#### T5.1 实现 `recover_stale_runs`

- 描述：调用 `process::cleanup_startup`；查询 `active_runs`；逐个 `cancel_run_immediately(..., "服务重启自动终止", &HashMap::new())`；汇总日志；进程 kill 失败不阻塞，DB 失败返回错误。
- 涉及文件：`src/engine.rs`、`src/process.rs`、`src/repo/run.rs`、`src/daemon.rs`。
- 产出物：启动恢复入口与汇总结构。
- 完成判据：
  - 遗留 running/terminating 全部 cancelled；
  - 原 running step 写 `服务重启自动终止`；
  - waiting Run 不动；
  - 单进程失败不阻塞启动；
  - 启动恢复不读取结果目录、不扫描 workspace `.main/.origin`。
- 前置依赖：T2.4、T1.5。
- 回退：启动不调用恢复，保留函数；但不得发布。

#### T5.2 调整 `daemon.rs` 启动顺序与日志

- 描述：构造 App 后先恢复，再清理结果目录，再启动 Scheduler/HTTP；记录 killed/already_exited/failed/runs_cancelled 汇总；不增加 workspace `.main/.origin` 启动扫描。
- 涉及文件：`src/daemon.rs`。
- 产出物：启动时序落地。
- 完成判据：
  - HTTP 可用前恢复已完成；
  - 遗留结果目录在进程清理后删除；
  - 日志包含恢复汇总；
  - 启动顺序不扫描 workspace 临时文件。
- 前置依赖：T5.1。
- 回退：恢复原顺序；启动恢复不得启用。

### M6 UI

#### T6.1 终止弹窗布局与样式

- 描述：终止弹窗底部改为左侧 `强制终止`、右侧 `[确认终止] [取消]`；新增 `terminate-foot`、`terminate-foot-right`、`btn-force-solid` 样式；确认终止改中性按钮。
- 涉及文件：`resource/ui/index.html`。
- 产出物：符合验收 1 的弹窗。
- 完成判据：
  - 按钮顺序、左右对齐、唯一红色实心按钮符合设计；
  - 弹窗正文补充强制终止说明；
  - 原有弹窗样式不被全局破坏。
- 前置依赖：无。
- 回退：恢复原 `[取消] [确认终止]`。

#### T6.2 强制终止二次确认弹窗与 YES 校验

- 描述：新增 `#forceTerminateModal`、`#forceConfirmInput`、`#forceConfirmBtn`、`#forceCancelBtn`；`syncForceConfirm` 按 `trim() === 'YES'` 启用；取消不请求。
- 涉及文件：`resource/ui/index.html`。
- 产出物：二次确认交互。
- 完成判据：
  - 初始禁用；
  - `yes/Yes/Y E S/NO/YESX/空` 均禁用；
  - ` YES ` 与 `YES` 启用；
  - 取消不产生请求；
  - 请求期间 `#forceConfirmBtn` 与 `#forceCancelBtn` 均可禁用。
- 前置依赖：T6.1。
- 回退：移除弹窗，强制入口隐藏。

#### T6.3 列表/详情入口与状态显隐

- 描述：`running` 显示“终止”打开普通弹窗；`terminating` 显示“强制终止”直接打开二次确认；target=OP running 普通确认置灰；等待/终态不显示。列表、Workflow 详情头部、OP 详情头部（`#opActionButtons`）三处统一。
- 涉及文件：`resource/ui/index.html`。
- 产出物：三处入口一致。
- 完成判据：
  - 列表、Workflow 详情、OP 详情 `#opActionButtons` 显隐一致；
  - OP running 可打开弹窗且普通确认禁用；
  - `terminating` 不经过普通弹窗。
- 前置依赖：T6.2。
- 回退：恢复原 `running` 才显示“终止”、OP running alert 阻止。

#### T6.4 前端请求与成功/失败处理

- 描述：普通终止不发送 body；强制终止发送 `{"force":true}`；请求期间禁用按钮；成功关闭强制确认弹窗与仍打开的普通弹窗、退出详情、刷新；失败保留页面并提示。
- 涉及文件：`resource/ui/index.html`。
- 产出物：完整前端链路。
- 完成判据：
  - 请求体正确；
  - 成功/失败分支符合设计；
  - 不把失败当成功关闭弹窗。
- 前置依赖：T6.3、T4.2。
- 回退：保留普通终止请求，隐藏强制入口。

### M7 测试、回归与文档

#### T7.1 Rust 单测

- 描述：为 process、repo、engine、executor 新增单测；更新 `src/tests/engine.rs` 的 App 构造。
- 涉及文件：`src/tests/...`、`src/process.rs`、`src/repo/run.rs`、`src/engine.rs`、`src/executor.rs`。
- 产出物：单测覆盖注册/身份/条件更新/取消事务/闸门/临时文件清理。
- 完成判据：`cargo test` 通过；新增用例覆盖 PROC/ENG/START/REG-FT-04 中可单测部分。
- 前置依赖：M1-M5。
- 回退：保留新增函数，删除不可靠测试不得上线。

#### T7.2 Python API/Process/Startup 集成测试

- 描述：新增测试文件，覆盖强制成功、失败重试、并发、terminating 升级、启动恢复、进程树 kill、部分输出回写、`.main/.origin` 清理与失败保留。
- 涉及文件：`tests/ui/test_force_terminate.py`（或按现有测试组织拆分）。
- 产出物：端到端测试。
- 完成判据：API/Process/Startup 用例全部通过；Windows 环境至少跑一次，Linux 环境至少跑一次进程组用例；API-FT-11/12 通过。
- 前置依赖：T4.2、T5.2。
- 回退：保留已通过的单测，集成失败项不得标记完成。

#### T7.3 Playwright UI 测试

- 描述：覆盖 UI-FT-01 至 UI-FT-09；使用真实后端与长任务 OP。
- 涉及文件：`tests/ui/test_force_terminate.py`。
- 产出物：UI 自动化用例。
- 完成判据：按钮布局、YES 校验、入口显隐、请求体、成功/失败页面全部通过。
- 前置依赖：T6.4。
- 回退：保留手工验收记录，但自动化未通过不得发布。

#### T7.4 全量回归与格式检查

- 描述：运行 Rust/UI 全量测试；检查 UTF-8 无 BOM + LF、`.ps1` CRLF + BOM、单函数 120 行、无自动提交。
- 涉及文件：全仓库。
- 产出物：回归记录。
- 完成判据：
  - `cargo test` 全量通过；
  - `python -m pytest tests/ui -q` 全量通过；
  - REG-FT-01 至 REG-FT-04 全部通过；
  - 编码/行尾/函数长度检查通过；
  - `git status` 仅含本次预期改动。
- 前置依赖：T7.1-T7.3。
- 回退：按失败用例回退对应任务，不得整体跳过。

#### T7.5 同步既有终止文档口径

- 描述：更新旧设计文档中“用户终止不使用 abort”“Workflow 不 kill 在跑 OP”等表述，补充 force 分支；保持与 proposal/design 一致。
- 涉及文件：
  - `docs/202610/20261014-2008_设计CLI工作流编排器/proposal-02-后端crud-05运行历史.md` 的 `3.5.6`、`4.7`
  - `docs/202610/20261014-2008_设计CLI工作流编排器/proposal-01-界面设计.md` 的 `12.4`、`19.5`
- 产出物：旧文档与本次设计一致。
- 完成判据：搜索 `force`、`强制终止`、`RUN_NOT_TERMINABLE`、`不 kill` 无矛盾表述。
- 前置依赖：T4.2、T6.4。
- 回退：只改本次新增章节，不动无关内容。

#### T7.6 Windows/Linux 手工强杀验收

- 描述：在 Windows 与 Linux 各启动一个派生孙进程、持续打印 stdout/stderr 的长 OP，执行强制终止，检查进程/心跳/DB/注册文件/步骤输出/workspace 临时文件。
- 涉及文件：部署环境，无代码改动。
- 产出物：双平台验收记录。
- 完成判据：
  - 包装脚本与孙进程均退出；
  - Run/step 状态正确；
  - step `raw_output` 含 kill 前 stdout，`error` 末尾为“强制终止”；
  - 本次 `.main-*` / `.origin-*` 已清理，workspace 无本次残留；
  - 注册文件清理；
  - 服务重启后遗留 Run 自动取消。
- 验收状态（2026-12-08）：
  - Windows：已通过 `test_ft_windows_grandchild_tree_and_heartbeat`，父子进程退出、心跳停止、Run/step 正确、注册文件清理；部分输出回写与 `.main/.origin` 清理需在本次补充验收。
  - Linux：本机无 WSL/Docker，按要求不使用云主机，未执行实际运行验收；Linux 进程组逻辑已做代码审查；本机缺少 `x86_64-linux-gnu-gcc`，交叉编译未完成，**转为遗留事务**，发布前需在可用 Linux 环境补验。
- 前置依赖：T4.2、T5.2。
- 回退：若某平台不满足，停止发布并回到 T1.4/T1.5 修正，不得只杀父进程上线。

## 3. 实现顺序与依赖

```text
M1 进程注册与 kill
  → M2 Repo 条件更新
  → M3 Engine 闸门
  → M4 API force 分支
  → M5 启动恢复
  → M6 UI
  → M7 测试、回归、文档
```

关键路径：

```text
T1.1 → T1.2 → T1.3 → T1.4
T1.1 → T1.6 → T4.2
T2.1 → T2.2 → T2.4 → T4.2 → T5.1 → T5.2 → T7.2 → T7.4
        ↘ T2.3 ↗
T3.1 → T3.2 → T3.3 → T3.4 → T3.5 ↗
T4.1 → T4.2 → T4.3 → T4.4
T6.1 → T6.2 → T6.3 → T6.4 → T7.3
```

- 主会话按顺序执行，不创建子 Agent、不并行改代码。
- M1/M2 无代码依赖，但 M3 同时依赖两者；先完成 M1/M2 可减少返工。
- M4 必须等 M1-M3 完成，否则无法验证“进程真死 + 迟到回调不覆盖”。
- M6 可在 M4 接口契约稳定后开始；M7 最后统一回归。

## 4. 外部依赖

| 依赖 | 用途 | 风险 |
| --- | --- | --- |
| `libc`（仅 Unix） | 负 PGID kill | 版本需与 Rust 1.89 兼容 |
| Windows `taskkill` | 进程树终止 | 系统自带，无额外安装 |
| `windows-sys`（仅 Windows） | `OpenProcess/GetProcessTimes` 身份探测 | 版本需与 `windows-service 0.8` 依赖树兼容；FFI 需处理空句柄与 `CloseHandle` |
| Windows 身份 API 权限 | 打开其它用户进程失败 | 失败时记 `PROBE_FAILED`，不误判为已退出 |
| Playwright | UI 集成测试 | 现有环境已具备 |
| 测试用 bash/powershell | 派生孙进程 | 需按平台提供脚本 |

## 5. 完成判据与命令

### 5.1 代码与单测

```text
cargo check
cargo test
```

要求：

- 新增 process/repo/engine 单测通过。
- 原有 Rust 用例通过；长耗时 ignored 保持 ignored。
- 无编译 warning 新增。

### 5.2 UI 与集成

```text
python -m pytest tests/ui -q
```

要求：

- 新增 UI-FT/API-FT/PROC-FT/START-FT 用例通过。
- 原有 `tests/ui` 全量通过。
- Windows 环境跑进程树用例；Linux 环境跑进程组用例。

### 5.3 手工验收

- 运行历史列表、Workflow 详情、OP 详情三处入口一致。
- 终止弹窗布局为 `[强制终止] ... [确认终止] [取消]`。
- 输入 `YES` 才可提交；取消不发请求。
- 强制终止后进程消失、Run/step 状态正确。
- 被 kill 的步骤保留已产生的 stdout/stderr，末尾为“强制终止”。
- 本次 `.main-*` / `.origin-*` 与结果目录已清理；失败 step 的结果目录与输出保留。
- 服务重启后遗留 `running/terminating` Run 自动取消，`waiting` Run 保留。

### 5.4 格式与仓库状态

- `.md/.rs/.py`：UTF-8 无 BOM + LF。
- `.ps1/.bat`：CRLF；`.ps1` 带 BOM。
- 单函数不超过 120 行。
- `git status` 只包含本次预期改动；不自动 commit/push。

## 6. 范围排除

- 跨机器远程 kill。
- 新增 Run/step 状态、`terminatedBy` 枚举、审计表/页面/列。
- Windows Job Object、Linux cgroup。
- WebSocket / SSE。
- 前端构建链。
- 普通终止语义、重跑/重试/can-retry 规则变更。
- 数据库字段/迁移。
- 非本机 daemon 启动的进程。
- 服务启动时扫描 workspace 历史 `.main-*` / `.origin-*`（后续优化）。

## 7. 回退与风险

| 风险 | 触发点 | 回退/处理 |
| --- | --- | --- |
| 等待重构影响所有 OP | T1.4 | 先跑全量 executor 回归；失败则回退到原等待逻辑，不进入 M4 |
| 条件更新改变既有幂等 | T2.2 | 以 repo 单测 + 全量 Rust 回归为检查点；失败回退条件 |
| Windows 进程树不完整 | T1.4/T7.6 | 停止发布，回到设计确认 Job Object 方案；不得只杀父进程 |
| 强制部分失败留下中间态 | T4.2 | 保持 running/terminating，允许重试；不得假收敛 |
| 部分输出与结果目录清理竞态 | T3.3/T3.4/T4.2 | Engine 在 force_pending 或 finish_step=0 时不清理结果目录；写库成功后才由强制终止处理器清理 |
| workspace 残留清理误删 | T1.6/T4.2 | 只按本次 `execId` 前缀删除；失败 step 仍 running 时不主动清理；清理失败只记日志 |
| 启动恢复 DB 失败 | T5.1 | 阻止启动并报错；不得带着 active Run 继续服务 |
| UI 与 API 契约漂移 | T6.4/T7.3 | 以 design 5.5/5.6 为准，补联动测试 |

## 8. 追溯关系

| 里程碑 | Proposal 目标 | Design 章节 |
| --- | --- | --- |
| M1 | 目标 3、6、8 | 5.1、5.2、9 |
| M2 | 目标 3、5、6、7 | 5.4、8 |
| M3 | 目标 3、5、7 | 5.3、6.1、6.2 |
| M4 | 目标 1、2、3、4、5、7、8 | 5.5、6.1、6.2、7.1 |
| M5 | 目标 6 | 5.7、6.3 |
| M6 | 目标 1、2 | 5.6、6.1、6.2 |
| M7 | 全部验收 | 14、15、16 |

| 验收 | 任务 |
| --- | --- |
| 1 | T6.1 |
| 2 | T6.2、T6.4 |
| 3 | T6.2、T6.4 |
| 4 | T4.1、T4.3 |
| 5 | T4.2、T4.3 |
| 6 | T2.4、T4.2 |
| 7 | T2.4、T4.2、T3.5 |
| 8 | T1.4、T4.2 |
| 9 | T4.2 |
| 10 | T4.2、T4.4、T2.3 |
| 11 | T2.2、T3.3、T3.4、T3.5 |
| 12 | T2.4、T5.1 |
| 13 | T5.1、T5.2 |
| 14 | T5.1 |
| 15 | T1.2、T1.5、T5.1 |
| 16 | T1.1-T1.4、T7.6 |
| 17 | T6.3、T6.4 |
| 18 | T4.3、T7.4 |
| 19 | T1.6、T2.3、T4.2、T7.2 |
| 20 | T1.6、T4.2、T7.2、T7.4 |
| 21 | T1.6、T4.2、T7.4 |

## 补充（2026-12-09）

本节为增量索引；任务已并入前文，不重复正文。

- [新增] T1.6：executor 临时文件清理与部分输出 helper。
- [新增] T4.2 增量：`force_terminate` 读取 stdout/stderr、组装 `outputs`、写库后清理。
- [新增] T2.3 / T2.4 增量：取消函数支持 `CancelOutput` 与 `raw_output/error` 回写。
- [新增] T3.3 / T3.4 增量：pending 或 0 行时不清理结果目录。
- [新增] T5.1 / T5.2 增量：启动恢复传空 outputs，不扫描 workspace。
- [新增] T7.2 / T7.4 / T7.6 增量：API-FT-11/12、REG-FT-04 与部分输出/清理验收。

待确认：无。
