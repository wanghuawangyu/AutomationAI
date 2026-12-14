# 强制终止运行 —— 技术设计

> 修订说明（2026-12-11）：本文的取消/失败节点语义已被需求 `20261211-1751_Workflow重试锚点语义` 扩展；重试起点的唯一判定与多锚点记录以新需求文档为准。
>
> 修订说明（2026-12-14）：OP 执行详情页终止入口补充自动刷新口径，见下「补充（2026-12-14）」。

## 补充（2026-12-14）：OP 执行详情终止按钮随终态清除

- [缺陷记录] OP 执行详情打开时 Run 为 running → 渲染「终止」按钮；实时输出轮询发现 Run 进入终态后走 `refreshOpAfterTerminal` 自动刷新——状态徽标、耗时、参数表、输出均更新，但按钮区不重渲染，「终止」按钮残留，点击后接口返回「Run 已处于终态，不可终止」。
- [新增] 抽出 `renderOpActionButtons(runData)`：仅 `running` 渲染终止、`terminating` 渲染强制终止，终态与 waiting 渲染空；`renderOpDetailHead`（打开详情）与 `refreshOpAfterTerminal`（终态自动刷新）共用。
- [排查结论] Workflow 执行详情无此问题：`refreshWfRunStatus → applyWfRunDiff` 在状态变化时调 `renderWfRunStatus` 重渲染按钮区，分支完整（running→终止 / terminating→强制终止 / 终态→重试+重跑 / 其余→'-'）。
- [测试] `tests/ui/test_exec.py::test_tc_x6_detail_terminate_button_clears_on_terminal`：真实执行 sleep 3s bash OP——running 时终止按钮存在 → 终态后按钮区清空且徽标更新为成功；同法验证 WF 详情终止按钮消失并切换为终态动作。回归 `test_exec + test_runs + test_history + test_force_terminate` 45/45。

### 修订二（2026-12-14 原子级口径）：终止按钮跟随当前执行记录状态

- [缺陷记录·二次] 上述「终态清除」口径不完整：wf run 仍有后续节点在跑时 `run.status` 保持 `running`，`refreshOpAfterTerminal` 按 Run 级快照渲染又会把终止按钮画回**已完成节点**的原子详情（用户实测：node 运行中点入其 OP 详情、等待该 node 完成后按钮残留）；而 op 类型 run 的 node 完成 = Run 完成 → 终态 → 清空，两入口行为不一致。
- [修订] `renderOpActionButtons(runData)` 改为 `renderOpActionButtons(status)`——跟随**当前查看的执行记录状态**（原子详情口径）：
  - `switchOpHistory(idx)`：按当前记录 `h.status` 渲染；
  - `refreshOpAfterTerminal`：按最新记录 `h.status` 渲染；
  - `renderOpDetailHead`：仅作无执行记录时的 Run 级初值兜底（waiting 且无记录场景）。
- [不变] 终止/强制终止的操作目标仍为整个 Run（`currentOpRunId`）；`terminating` 渲染强制终止、`running` 渲染终止的分支不变。
- [测试·扩展] TC-X6 补充场景：wf 链 `start → A(sleep 3) → B(sleep 3) → end`，A 运行中点入其原子详情（终止按钮存在）→ A 完成、wf run 因 B 仍在跑保持 `running` → 原子详情终止按钮消失、状态徽标更新为成功。回归 `test_exec + test_runs + test_history + test_force_terminate + test_clipboard` 48/48。
- [实施注意·测试] 画布测试节点必须显式传 `x/y`（默认同坐标会重叠，点击被上层节点 subtree 拦截）；后续节点须耗时（echo 秒完会让 wf run 瞬间终态，竞争窗口过小造成假绿）。


## 1. 设计目标与约束

### 1.1 技术目标

在现有“普通终止”之外增加一条独立的强制终止路径：

- 通过 `POST /api/runs/{runId}/terminate` 的可选 `force` 参数区分普通终止与强制终止。
- 强制终止杀死当前 Run 下全部在跑 OP 的进程树/进程组，取消全部 waiting step，Run 直接落 `cancelled`。
- 手工强杀的 running step 保留 kill 前 stdout/stderr，`error` 末尾追加“强制终止”，Run 的 `terminated_by` 仍为 `cancelled`。
- 强制终止确认退出后，程序清理本次执行留在 workspace 的 `.main-*` / `.origin-*`；结果目录在输出写库成功后清理；失败 step 仍 running 时文件保留供重试。
- 强制终止失败不假收敛，已 kill 的 step 可以先落 `cancelled`，剩余 running step 可重试。
- 服务启动时清理上次进程遗留的进程注册，并把遗留 `running/terminating` Run 收敛为 `cancelled`，running step 写 `error='服务重启自动终止'`。
- 通过条件更新和 Engine 侧的强制终止闸门，抑制迟到完成回调与强制终止后的新步骤派发。

### 1.2 既有约束

- 单机 daemon、单实例运行；只处理本机 daemon 启动的进程。
- 不新增 Run 状态或 `terminatedBy` 枚举。
- 不新增独立审计表、审计页面或运行历史列。
- 不改变普通终止“不 kill 在跑 OP、Workflow 可能先 `terminating`”的语义。
- 不改变重跑、重试、can-retry 规则。
- 不引入 WebSocket / SSE，不引入前端构建链。
- `.main-*` / `.origin-*` 必须留在 workspace，不能移到结果目录；用户脚本默认工作目录就是 workspace。
- 本次不做 workspace 历史残留的启动扫描，只在正常执行结束和强制终止成功后清理本次执行文件。
- 单函数体不超过 120 行；`.md` / `.rs` / `.py` 使用 UTF-8 无 BOM + LF。
- 完成修改后不自行 `git add/commit/push`。

## 2. 术语与状态口径

| 术语 | 技术口径 |
| --- | --- |
| 普通终止 | `force=false`；停止派发、取消 waiting，在跑 OP 自然收敛；必要时经过 `terminating` |
| 强制终止 | `force=true`；kill 全部在跑 OP 进程树，取消 waiting，Run 直接落 `cancelled` |
| 被杀步骤 | 强制终止开始时 `status='running'`，且 kill 结果为 `Killed` 或 `AlreadyExited` 的 step |
| 部分输出 | kill 前已经写入结果目录 `stdout` / `stderr` 的内容；终止后回写到 step 结果 |
| 重启自动终止 | 服务启动时对上次进程遗留的 `running/terminating` Run 做一次立即取消 |
| 进程注册 | `<runDir>/.ai_auto_proc/<execId>.json`，记录 PID、PGID、启动标识等 |

状态口径：

- 手工强制终止成功：Run `status='cancelled'`、`terminated_by='cancelled'`；原 running step `status='cancelled'`，`raw_output=kill 前 stdout`，`error=kill 前 stderr + "\n强制终止"`（stderr 为空时仅“强制终止”）；waiting step `status='cancelled'`、`error` 为空。
- 手工强制终止失败：Run 不落 `cancelled`；target=Workflow 保持/转为 `terminating`，target=OP 保持 `running`；已 kill 成功的 step 落 `cancelled` 并回写部分输出，`error` 末尾追加“强制终止”；失败 step 保持 `running`，结果目录与输出保留，强制终止流程不清理其 `.main-*` / `.origin-*`；waiting 已取消，不恢复。
- 重启自动终止：Run `status='cancelled'`、`terminated_by='cancelled'`；原 running step `error='服务重启自动终止'`；waiting step `error` 为空；本次不读取结果目录回写部分输出。
- 普通终止保持原口径，不写“强制终止”。

## 3. 现状核对与设计边界

### 3.1 现状事实

- `src/api/run.rs::run_terminate` 当前没有请求体；终态返回 `400 VALIDATION_ERROR`；`terminating` 幂等返回 200；target=OP 且 step running 返回 `409 RUN_NOT_TERMINABLE`；waiting 直接 `finalize_run`；running 时调用 `app.cancel(&id, "user")`，按 `terminate_via_terminating(target_kind, has_running_step)` 决定是否进入 `terminating`。
- `src/engine.rs::LiveRun` 只有 `cancel: AtomicBool` 与 `reason: Mutex<Option<&'static str>>`；`drive_op` 与 `drive_wf` 都没有强制终止分支。
- `src/executor.rs::execute` 已持有 `Child` 并注册进程；spawn 失败、PID 获取失败等早退分支已有零散 `remove_file`，需统一收敛到 `cleanup_exec_files`，避免 `ensure_result_dir` 失败时留下 `.origin`。
- `src/repo/run.rs::finish_step` 与 `finalize_run` 都是无条件更新；迟到的完成结果可以覆盖已取消状态。
- `src/daemon.rs` 当前在构造 `App` 前清理遗留结果目录，构造后立即启动 Scheduler；没有启动恢复。
- `resource/ui/index.html` 的 `terminateModal` 只有 `[取消] [确认终止]`；`openTerminate` 对 target=OP 且 step running 直接 alert 阻止；`doTerminate` 不发送请求体；`terminating` 状态没有终止入口。

### 3.2 设计边界

- 进程标识优先使用运行目录注册文件，不新增数据库字段，不做 schema 迁移。
- 不改变现有终态拒绝的 `400 VALIDATION_ERROR`，避免扩大本次改动范围；既有文档中的 409 口径在文档同步任务中统一到实际实现。
- 普通终止在 target=OP 且 step running 时仍返回 `409 RUN_NOT_TERMINABLE`；只有 `force=true` 绕过。
- 强制终止的同步等待必须有界；不以“数据库已取消”代替“进程已确认退出”。
- 强制终止成功后不等待 Workflow 自然结束；Engine 只负责停止派发和退出，不再覆盖 Run 终态。

## 4. 总体架构

### 4.1 分层与依赖方向

```text
resource/ui/index.html
        │  POST /api/runs/{runId}/terminate {force}
        ▼
src/api/run.rs
        │  force 分支
        ├── App::begin_force / arm_force / dispatch_gate
        ├── repo: 取消 waiting、查询 running、落终态
        └── src/process.rs: 读取注册、校验身份、kill 进程树
                │
                ▼
        OS 进程树 / 进程组

src/executor.rs
        │  spawn 后注册进程
        └── src/process.rs

src/engine.rs
        │  force_pending / dispatch_gate 闸门
        └── repo: 条件更新 finish_step / finalize_run

src/daemon.rs
        └── engine::recover_stale_runs → process::cleanup_startup + repo::cancel_run_immediately
```

依赖方向：

- `api` 依赖 `engine`、`repo`、`process`。
- `engine` 依赖 `executor`、`repo`、`process`（只通过 `LiveRun` 闸门，不直接读注册文件）。
- `executor` 依赖 `process`。
- `repo` 不依赖 `process`。
- `process` 不依赖 `engine` / `repo`，只依赖 `run_dir` 与 OS。

### 4.2 新增模块

新增 `src/process.rs`，并在 `src/main.rs` 声明 `mod process;`。职责：

- 进程注册文件的写入、读取、删除、启动扫描。
- 进程身份探测与校验。
- Windows / Linux 进程树 kill 与有界等待。
- 返回结构化 kill 结果，供 API 与启动恢复消费。

### 4.3 Engine 闸门

`LiveRun` 增加：

```rust
pub struct LiveRun {
    pub cancel: AtomicBool,
    pub reason: Mutex<Option<&'static str>>, // "timeout" | "user" | "force"
    pub force_pending: AtomicBool,
    pub dispatch_gate: tokio::sync::RwLock<()>,
}
```

- `dispatch_gate` 的读锁由 `drive_op` 与 `run_node_once` 在“插入/启动 step”期间持有。
- 强制终止在取消 waiting、查询 running、kill、落终态期间持有写锁。
- 强制终止拿到写锁后，`drive_op` / `run_node_once` 无法再插入或启动新 step；在等待写锁之前已启动的 step 会被随后的 running 查询覆盖并 kill。
- `drive_op` / `run_node_once` 拿到读锁后必须再次检查 `cancel/force_pending`，防止在等待锁期间强制终止已经开始。

## 5. 模块划分与职责

### 5.1 `src/process.rs`

#### 5.1.1 数据结构

```rust
pub struct ProcMeta {
    pub exec_id: String,
    pub run_id: String,
    pub step_id: String,
    pub activation: i64,
    pub retry: i64,
    pub pid: u32,
    pub pgid: Option<i32>,
    pub identity: String,
    pub started_at_ms: i64,
}

pub enum KillOutcome {
    AlreadyExited,
    Killed,
    Failed(String),
}

pub enum ProbeResult {
    Missing,
    Found { identity: String, cmdline: String },
    Error(String),
}

pub struct ProcGuard {
    path: PathBuf,
}
```

注册文件路径：

```text
<runDir>/.ai_auto_proc/<execId>.json
```

`execId` 校验拒绝空串、`.`/`..`、`/`、`\`、NUL 及包含路径分隔符的片段，允许实际业务中出现的 Unicode/数字/连字符，避免误伤既有运行 ID。

字段：

```json
{
  "execId": "run_step_1_1",
  "runId": "run",
  "stepId": "step",
  "activation": 1,
  "retry": 1,
  "pid": 12345,
  "pgid": 12345,
  "identity": "linux-starttime-or-windows-creation-date",
  "startedAtMs": 1760000000000
}
```

写入方式：先写 `<execId>.json.tmp`，`sync_all` 后 rename；Windows 目标已存在时先删除再 rename（execId 唯一，正常不会发生）。任一步失败删除临时文件并返回错误，由执行器终止子进程。

#### 5.1.2 进程身份

- `probe_identity(pid, exec_id) -> ProbeResult`：`Missing` 表示进程不存在；`Found` 表示进程存在，`identity` 可能为空；`Error` 表示探测命令/读取失败，不能据此判断进程已退出。
- Linux：
  - 读取 `/proc/<pid>/stat`，取 `)` 之后的第 20 个字段（starttime，字段 22）；
  - 读取 `/proc/<pid>/cmdline`，NUL 分隔拼成字符串，必须包含 `execId`；
  - `/proc/<pid>` 不存在 → `Missing`；存在但 stat/cmdline 读取失败 → `Error`；
  - 两者都匹配才视为同一进程。
- Windows：
  - 使用 `windows-sys` 调 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid)`；先用 `GetExitCodeProcess` 排除已退出但句柄仍可查询的进程（退出码非 `STILL_ACTIVE=259` 直接 `Missing`），再用 `GetProcessTimes` 取 creation `FILETIME` 转成 `u64` 字符串作为 identity；不依赖 PowerShell/CIM，避免每次启动的冷启动延迟。
  - `OpenProcess` 失败：`ERROR_INVALID_PARAMETER`（进程不存在）→ `Missing`；`ERROR_ACCESS_DENIED` 或其它错误 → `Error`。
  - `GetExitCodeProcess` 失败 → `Error`；退出码非 `STILL_ACTIVE` → `Missing`；`GetProcessTimes` 失败 → `Error`；成功 → `Found { identity, cmdline: "" }`（Windows 无 cmdline 字段，身份靠 exit code + creation time）。
  - 句柄用 `CloseHandle` 释放，失败路径也必须释放。
- 判定顺序：
  1. `Missing`：进程已不存在，视为 `AlreadyExited`；删除注册文件。
  2. `Error`：无法确认存活，不 kill；手工强杀记 `PROBE_FAILED`/失败，启动恢复保留记录并记日志，下次启动重试。
  3. `Found` 但注册 identity 为空：无法确认身份，不 kill；手工强杀记 `IDENTITY_UNKNOWN`/失败，启动恢复只清理记录。
  4. `Found` 且注册 identity 非空但不匹配：原进程已退出、PID 被复用，视为 `AlreadyExited`；不 kill，删除注册文件。
  5. `Found` 且 identity 匹配：Linux 还要求 cmdline 含 `execId`，满足则执行 kill；Windows 只看 creation time，满足即执行 kill。Linux identity 匹配但 cmdline 不含 `execId` 视为不匹配，按 `AlreadyExited` 处理。
- 注册时 `ProbeResult::Error` 或 `Found { identity: "" }`：注册文件写 `identity=""`，不阻断执行；强制终止遇到空 identity 记 `IDENTITY_UNKNOWN`，遇到 `Error` 记 `PROBE_FAILED`，均不做无依据的 kill。

#### 5.1.3 kill 实现

`kill_tree(meta)` 先调用 `probe_identity`：

- `Missing` → `AlreadyExited`；
- `Error` → `Failed("PROBE_FAILED")`，不 kill；
- `Found { identity: "" }` → `Failed("IDENTITY_UNKNOWN")`，不 kill；
- `Found` 且 identity 不匹配，或 Linux identity 匹配但 cmdline 不含 `execId` → `AlreadyExited`；
- `Found` 且 identity 匹配：Linux 还要求 cmdline 含 `execId`，Windows 只看 identity；满足后进入平台 kill。

`Failed(String)` 的 reason 至少包含 `PROCESS_NOT_FOUND`、`IDENTITY_UNKNOWN`、`PROBE_FAILED`、`KILL_TIMEOUT`、`PERMISSION_DENIED`、`KILL_FAILED`；taskkill 非权限类失败用 `KILL_FAILED`。

- Linux：
  - 执行器启动时调用 `cmd.as_std_mut().process_group(0)`，使包装脚本成为进程组组长；
  - `pgid = pid`；
  - 先 `libc::kill(-pgid, SIGTERM)`，等待 1 秒；
  - 再 `probe_identity` 并用 `libc::kill(-pgid, 0)` 检查进程组：父进程 `Missing` 但组内仍有孙进程时不得提前成功，必须继续 `libc::kill(-pgid, SIGKILL)`；`Error` 返回 `Failed("PROBE_FAILED")`；父进程仍匹配或组仍存活则升级 SIGKILL，再等待 2 秒并按组 probe；组仍存活返回 `Failed("KILL_TIMEOUT")`；
  - `ESRCH` 视为已退出；`EPERM` 等返回失败。
- Windows：
  - 不新增 Job Object；包装脚本会等待子进程，父子树在 kill 时仍存在；
  - 执行 `taskkill /PID <pid> /T /F`；
  - 退出码 0 视为成功；进程不存在视为已退出；其它退出码返回失败；
  - 再按 identity 轮询最多 3 秒：`Missing` 成功；`Error` 返回 `Failed("PROBE_FAILED")`；仍匹配返回 `Failed("KILL_TIMEOUT")`。
- 统一有界等待：单进程最多 3 秒；批量 kill 使用 `JoinSet` 并行，总耗时按最慢进程计，不按进程数线性累加。

另提供 `kill_tree_unchecked(pid, pgid)`，仅用于执行器刚 spawn、且 `try_wait` 确认子进程仍在运行的注册失败窗口：跳过 identity 校验，直接按平台杀进程树（Linux `-pgid`、Windows `taskkill /T /F`），有界等待；失败再回退 `Child::kill()`。

#### 5.1.4 启动扫描

```rust
pub async fn cleanup_startup(run_dir: &Path) -> StartupCleanup;
```

- 扫描 `.ai_auto_proc/*.json`，并删除残留 `*.json.tmp`；
- 无效 JSON 或路径不合法：删除文件并记日志；
- 身份可验证且仍存活：kill，成功后删除文件；失败保留文件并记日志；
- 已退出或身份不匹配：删除文件；
- `ProbeResult::Error`：保留文件并记日志，下次启动重试；
- 空 identity：无法验证，删除文件并记日志，不 kill；
- 不因单个失败中断启动。

### 5.2 `src/executor.rs`

#### 5.2.1 Exec ID

把现有重复的 `format!("{}_{}_{}_{}", ...)` 抽成：

```rust
pub fn exec_id(ids: &ExecIds<'_>) -> String
```

结果目录、main 文件、注册文件统一使用同一 `execId`。workspace 下的临时文件命名固定为 `.main-<execId>-<opId>.<ext>` 与 `.origin-<execId>-<opId>.prompt`，清理时按 `execId` 前缀匹配，不依赖 `opId` 和客户端类型。

#### 5.2.2 启动与注册

```text
cmd.spawn()
  → child.id()
  → 组装 ProcMeta
  → process::register(...)
      ├── 成功：继续写 stdin、等待
      └── 失败：kill 子进程树，返回 failed
```

- Linux 在 `spawn` 前设置 `process_group(0)`，`pgid = pid`。
- Windows `pgid = None`。
- 注册失败（文件写入失败）时先用 `try_wait` 确认子进程仍在，再用 `kill_tree_unchecked` 杀进程树（刚 spawn，PID/PGID 归属确定），失败回退 `Child::kill()`，有界等待后返回 failed；避免留下包装脚本的孙进程。identity 探测失败只写空 identity，不阻断正常执行。

#### 5.2.3 等待与超时

旧实现通过 `wait_with_output()` 消费 `Child`，无法在超时后 kill；当前已改为先取走 stdout/stderr 再等待。强制终止相关部分维持：

```text
take stdout/stderr
  → 两个 tokio task 分别 read_to_end
  → child.stdin 写入并关闭
  → timeout(child.wait())
      ├── 正常退出：join 两个读取 task，按原逻辑解析
      └── 超时：process::kill_tree(meta)
              → 有界等待 child.wait()
              → 返回 timeout；kill 失败时 error 追加原因
```

- 正常结束、失败、超时 kill 成功都通过 `ProcGuard` 的 `Drop` 删除注册文件；超时 kill 失败时调用 `ProcGuard::keep()` 保留注册文件并记日志，交给启动清理重试，避免留下无法追踪的孤儿进程。
- 被强制终止时，executor 看到 `child.wait()` 返回非零退出，仍按原逻辑返回 `failed`；Engine 侧通过 `force_pending` 抑制落库。强制终止处理器不依赖这个迟到返回值，而是在 kill 确认后自行从结果目录读取 `stdout` / `stderr`，避免与 Engine 的收尾竞态。
- `execute` 在所有返回路径统一调用 `cleanup_exec_files(workspace, execId)`，删除 `.main-*` / `.origin-*`；`ensure_result_dir`、`result_dir` 失败等早退路径也不能留下 `.origin`。
- 结果目录正常路径仍由 Engine / client_test 收尾清理；强制终止路径由强制终止处理器在读取输出并写库成功后清理，Engine 在 `force_pending` 或 `finish_step=0` 时不得提前删除。

#### 5.2.4 强制终止的输出与临时文件 helper

```rust
pub struct CapturedOutput {
    pub stdout: String,
    pub stderr: String,
}

pub fn cleanup_exec_files(workspace: &Path, exec_id: &str) -> usize;
pub async fn read_partial_output(root: &Path, ids: &ExecIds<'_>) -> CapturedOutput;
pub fn compose_cancel_error(stderr: &str, reason: &str) -> String;
```

- `cleanup_exec_files`：删除 workspace 下文件名以 `.main-{exec_id}-` 或 `.origin-{exec_id}-` 开头的普通文件；只处理本次 `execId`，不扫描其它文件，不递归，失败只记日志。
- `read_partial_output`：定位 `<runDir>/.ai_auto_result-<execId>`，读取 `stdout`、`stderr`；文件不存在或读取失败按空串处理，不把读取失败当成 kill 失败。
- `compose_cancel_error`：对 stderr 做 `trim_end`；为空返回 `reason`，非空返回 `stderr + "\n" + reason`。stdout 原样写入 `raw_output`，不附加提示语。
- `execute` 的正常结束、spawn 失败、PID 获取失败、结果目录创建失败、超时/异常路径都走 `cleanup_exec_files`；强制终止处理器在写库成功后也调用同一函数，重复删除是幂等的。

### 5.3 `src/engine.rs`

#### 5.3.1 App 与 LiveRun

`App` 增加：

```rust
pub force_inflight: tokio::sync::Mutex<HashSet<String>>,
```

方法：

- `begin_force(run_id) -> bool`：只原子插入 `force_inflight`（占位），不置 `force_pending/cancel`；已存在则返回 false。这样第二个强制请求和普通终止在拿到写锁前就能看到 inflight，立即返回 409；失败重试时 `end_force` 已移除 inflight，可再次成功；已有 live 时复用同一 `Arc`。
- `arm_force(run_id)`：必须在持有 `dispatch_gate.write()` 且重读 Run 为 active 后调用；先置 `force_pending=true`，再置 `cancel=true`、`reason=Some("force")`。顺序不可反，避免 Engine 看到 cancel 但未见 pending 时抢先落终态。
- `end_force(run_id)`：移除 `force_inflight`，不清 `force_pending`；只由成功占用 inflight 的请求调用。
- `is_force_inflight(run_id) -> bool`。
- `force_pending(run_id) -> bool`：只读 `live` 中已有条目；不存在返回 false，不创建。
- `forget_live_if_terminal(run_id)`：Run 已终态时从 `live` 移除；Engine 任务仍持有 Arc 不受影响。

`live_of` 创建 `LiveRun` 时初始化 `force_pending=false`、`dispatch_gate=RwLock::new(())`。

#### 5.3.2 `spawn_run`

- 启动前检查 `cancel`：
  - 若 `force_pending`：直接返回，不写终态，由强制终止处理器负责；
  - 否则按现有逻辑经 `engine_finalize(cancelled)` 并移除 live。
- `drive_op/drive_wf` 返回后：
  - Run 已终态或 `force_pending=false`：移除 live；
  - Run 仍 active 且 `force_pending=true`：保留 live，供重试强制终止使用。

#### 5.3.3 `drive_op`

1. `live = app.live_of(run_id)`；检查 `cancel`，为真且 `force_pending` 直接返回，否则按现有逻辑落 `cancelled`。
2. 获取 `live.dispatch_gate.read().await`；拿到读锁后再次检查 `cancel/force_pending`，任一为真则返回。
3. 调用 `repo::start_step(record_id, run_id, now_ms())`：事务内仅允许 step `waiting → running` 且 Run 为 `waiting/running`，并 `flip_run_running`；返回 `false` 直接返回，不执行。
4. 释放读锁后执行 `executor::execute`。
5. `execute` 返回后重新获取 `dispatch_gate.read()`；拿到读锁后检查 `force_pending`，为真则**不清理结果目录**并返回，不调用 `finish_step/finalize_run`，把结果目录留给强制终止处理器读取 stdout/stderr 并统一清理。
6. 在读锁内写 `finish_step`；若受影响行数为 0（已被强制终止抢先取消），**不清理结果目录**并返回，不落 Run 终态；释放读锁。
7. 正常路径清理结果目录，并通过 `engine_finalize` 落 Run 终态。

`engine_finalize`（async，所有 Engine 终态写入唯一入口）：

```rust
async fn engine_finalize(app: &App, live: &LiveRun, run_id: &str, status: &str, ...) -> usize {
    // 与强制终止的 write 锁互斥：force 先拿 write 时，Engine 不会抢写终态
    let _gate = live.dispatch_gate.read().await;
    if live.force_pending.load(Ordering::SeqCst) { return 0; }
    db(app, |c| repo::finalize_run(...))
}
```

所有 Engine 终态写入统一走该 helper；OP 不存在、Client 缺失等早退失败也不例外。`engine_finalize` 内部会获取 `dispatch_gate.read`，而 `RwLock` 读锁不可重入：早退失败必须在获取读锁前处理，或先释放读锁再调用；`spawn_run` 启动前按 `cancel` 落 `cancelled` 的分支也走 `engine_finalize`，避免与刚拿到写锁的强制终止抢写。

#### 5.3.4 `run_node_once`

每个 retry/activation 循环：

1. 检查 `live.cancel`。
2. 获取 `dispatch_gate.read().await`。
3. 拿到读锁后再次检查 `cancel/force_pending`；任一为真则返回 `cancelled`。
4. `repo::insert_step_if_run_active` 插入 waiting step；返回 `None` 则返回 `cancelled`。
5. `repo::start_step(record_id, run_id, now_ms())` 置 running；返回 `false` 则返回 `cancelled`。
6. 释放读锁。
7. 调用 `executor::execute`。
8. `execute` 返回后重新获取 `dispatch_gate.read()`；拿到读锁后检查 `force_pending`，为真则**不清理结果目录**并返回 `cancelled`，不写 `finish_step`，由强制终止处理器读取输出并清理。
9. 在读锁内写 `finish_step`；若受影响行数为 0（已被强制终止抢先取消），**不清理结果目录**并返回 `cancelled`，不再按 timeout/retry 继续；释放读锁。
10. 正常则清理结果目录，按 timeout/retry 逻辑继续。

#### 5.3.5 `drive_wf`

- 每轮开头检查 `live.cancel`：
  - 若 `force_pending`：直接返回，不落终态；
  - 否则按现有逻辑落 `cancelled/timeout`。
- `wf_by_id` 缺失等早退失败也通过 `engine_finalize`，避免与强制终止抢写。
- `ready.is_empty()` 分支写终态前检查 `force_pending`；为真则返回。
- join 在飞节点后仍按现有逻辑 walk_edge；下一轮开头会因 `cancel` 退出。
- 超时分支设置 `cancel/reason=timeout` 后 continue，下一轮按现有逻辑收敛；若同时 `force_pending`，强制终止优先。

#### 5.3.6 防派发闸门时序

```text
强制终止                           drive_op / run_node_once
   │                                   │
   │                              检查 cancel（false）
   │                                   │
   │                           acquire dispatch_gate.read
   │                                   │
   │                          再次检查 cancel/force_pending
   │                                   │
   │                          insert(仅 WF) + start_step
   │                                   │
   │                           release read
   ├── begin_force 占位
   ├── acquire dispatch_gate.write ────┘
   ├── arm_force：pending → cancel
   ├── 取消 waiting
   ├── 查询 running
   ├── kill 进程树
   └── 落终态 / 返回失败

Engine 写 step/Run 终态：
   acquire dispatch_gate.read → 检查 force_pending → finish_step / finalize_run → release read
```

强制终止拿到写锁后，新的 `drive_op` / `run_node_once` 会被挡在读锁外；拿到读锁后再次检查 `cancel/force_pending`，因此不会插入或启动新 step。`finish_step` 与 `engine_finalize` 也持同一把读锁，因此强制终止在 `arm_force` 之后，Engine 不可能抢写 step/Run 终态；最多等待写锁释放后发现 `force_pending` 并放弃。

### 5.4 `src/repo/run.rs`

新增/改造函数：

```rust
pub struct CancelOutput {
    pub raw_output: Option<String>,
    pub error: String,
}
```

| 函数 | 作用 |
| --- | --- |
| `insert_step_if_run_active` | 事务内检查 Run 为 `waiting/running`，插入 step 并 `flip_run_running`；否则返回 `None` |
| `start_step(conn, record_id, run_id, started_at)` | 事务内：先 `UPDATE job_runs SET status='running' WHERE run_id=? AND status='waiting'`（已 running 则 0 行也继续）；再 `UPDATE step_records SET status='running', started_at_ms=? WHERE record_id=? AND run_id=? AND status='waiting' AND EXISTS (SELECT 1 FROM job_runs WHERE run_id=? AND status IN ('waiting','running'))`；step 未命中则回滚返回 false |
| `finish_step` | 增加 `AND status='running'`，返回受影响行数 |
| `finalize_run` | 增加 `AND status IN ('waiting','running','terminating')`，返回受影响行数 |
| `cancel_waiting_steps` | `UPDATE ... SET status='cancelled' WHERE run_id=? AND status='waiting'`，不写 error |
| `cancel_steps(conn, run_id, record_ids, default_error, outputs)` | 按 record_id 列表把 running step 置 `cancelled`；有 `CancelOutput` 时写 `raw_output` 和该 error，否则写 `default_error`；写 `finished_at_ms`、`duration_ms`、`timed_out=0` |
| `set_run_terminating_if_running` | `running → terminating`，更新 `updated_at_ms`，用于强制终止失败后的 Workflow Run |
| `cancel_run_immediately(conn, run_id, default_error, outputs)` | 事务内取消 waiting/running step 并把 Run 置 `cancelled`；Run 已终态则回滚返回 false |
| `active_runs` | 查询 `status IN ('running','terminating')` 的 Run，供启动恢复 |

`cancel_run_immediately` 事务顺序：

1. 查询 Run 的 `started_at_ms` 与状态；非 `waiting/running/terminating` 返回 `false`。
2. 查询全部 running step 的 `record_id`、`started_at_ms`。
3. 逐个条件更新 running step（`WHERE record_id=? AND status='running'`）：
   - `status='cancelled'`
   - `error=<outputs[record_id].error>`；无对应输出时用 `default_error`
   - `raw_output=<outputs[record_id].raw_output>`；`None` 时保留原值，不覆盖已有输出
   - `finished_at_ms=now`
   - `duration_ms=now-started`（started 为空时用 created_at_ms）
   - `timed_out=0`
   - 不写 `exit_code`
4. 更新 waiting step：`UPDATE ... SET status='cancelled' WHERE run_id=? AND status='waiting'`，不写 error。
5. 更新 Run：
   - `status='cancelled'`
   - `terminated_by='cancelled'`
   - `timeout_step_id=NULL`、`timeout_op_name=NULL`
   - `finished_at_ms=now`、`duration_ms=now-started`（started 为空时用 `created_at_ms`）
   - `updated_at_ms=now`
   - `WHERE run_id=? AND status IN ('waiting','running','terminating')`
6. 若 Run 更新行数为 0：回滚，返回 `false`。
7. 提交。

强制终止失败的部分收敛使用 `cancel_steps`，不调用 `cancel_run_immediately`。`cancel_steps` 同样只更新 `status='running'` 的 step；若 step 在 kill 前已自然完成并落 `success`，保留其终态，Run 仍按强制终止收敛。对已确认 kill 的 step，`outputs` 必须传入从结果目录读出的 stdout/stderr；未确认退出的 step 不进入该列表，也不传输出。

启动恢复调用 `cancel_run_immediately(..., "服务重启自动终止", &HashMap::new())`，本次不回写部分输出。

### 5.5 `src/api/run.rs`

#### 5.5.1 请求体解析

`run_terminate` 签名改为：

```rust
pub async fn run_terminate(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Resp
```

解析规则：

```text
body=None            → force=false
body={}              → force=false
body={"force":false} → force=false
body={"force":true}  → force=true
body 非对象          → 400 VALIDATION_ERROR
force 非 bool        → 400 VALIDATION_ERROR
```

#### 5.5.2 分支顺序

```text
1. 解析 force
2. 查询 Run；不存在 → 404 RUN_NOT_FOUND
3. force=true → force_terminate（必须在 terminating 幂等判断之前）
4. force=false：
   a. force_inflight 或 force_pending → 409 FORCE_TERMINATE_IN_PROGRESS
   b. Run 终态 → 400 VALIDATION_ERROR
   c. terminating → 200 {"ok":true}
   d. target=OP 且 step running → 409 RUN_NOT_TERMINABLE
   e. waiting → finalize_run(cancelled)
   f. running → app.cancel("user")，按现有 terminate_via_terminating 逻辑
```

#### 5.5.3 `force_terminate`

```text
begin_force 占位失败（force_inflight 已存在）→ 409 FORCE_TERMINATE_IN_PROGRESS
（force_pending 不阻止失败重试；begin_force 只占位，不置 pending/cancel）
获取 live.dispatch_gate.write()
重新读取 Run；终态 → forget_live_if_terminal、释放写锁、end_force、400 VALIDATION_ERROR
arm_force：force_pending=true → cancel=true → reason=force
取消 waiting step
查询 running step
  ├── 无 running：cancel_run_immediately("强制终止", 空 outputs)
  └── 有 running：
      对每个 step 读取注册文件并 kill（并行，有界等待）
      对每个 Killed/AlreadyExited 的 step：
        读取 <runDir>/.ai_auto_result-<execId>/stdout 和 stderr
        outputs[recordId] = CancelOutput {
            raw_output: Some(stdout),
            error: compose_cancel_error(stderr, "强制终止")
        }
      全部成功 → cancel_run_immediately("强制终止", outputs)
                写库成功后逐个 cleanup_result_dir(成功列表的 ids) + cleanup_exec_files(workspace, execId)
      任一失败 → cancel_steps(成功列表, "强制终止", outputs)
                写库成功后只清理成功列表的结果目录，并按 execId 幂等清理 .main/.origin
                失败列表不清理
                target=Workflow → set_run_terminating_if_running
                返回 409 FORCE_TERMINATE_FAILED + failedSteps

cancel_run_immediately 返回 false：
  ├── 重读 Run 为 cancelled → 幂等成功 200，forget_live_if_terminal
  └── 重读 Run 为 success/failed/timeout → 409 FORCE_TERMINATE_FAILED
      reason=RUN_ALREADY_TERMINAL，并 forget_live_if_terminal
所有退出路径均释放写锁；仅本次 `begin_force` 成功时才 `end_force`（避免误删并发请求的 inflight）。成功、幂等成功或 Run 已终态时 forget_live_if_terminal。
```

输出读取和清理的顺序不可反：

- 必须先 kill 并确认退出，再读结果目录，避免读到仍在写入的半行；
- 必须先把 `raw_output/error` 写库成功，再删除结果目录；`.main-*` / `.origin-*` 由 `execute` 返回时清理，或由强制终止处理器在写库后再次幂等清理，二者不要求严格晚于写库；写库失败时保留结果目录，重试还能重新读取；
- Engine 在 `force_pending=true` 或 `finish_step` 命中 0 行时不得清理结果目录，结果目录由强制终止处理器在读库成功后清理；否则会和读取部分输出竞态。
- 只清理本次 `execId` 的文件，不能按 `.main-*` 通配删除其它执行或用户文件；
- 清理失败只记日志，不回滚已完成的取消；失败 step 的文件必须保留。

失败响应：

```json
{
  "error": {
    "code": "FORCE_TERMINATE_FAILED",
    "message": "强制终止失败：1 个进程未能确认退出",
    "details": {
      "failedSteps": [
        { "stepId": "step-1", "opName": "deploy", "reason": "KILL_TIMEOUT" }
      ]
    }
  }
}
```

`message` 带失败数量和首个原因，保证前端 `errorText` 不扩展也能看到有效信息。

数据库写入错误（`cancel_steps` 或 `cancel_run_immediately` 返回 SQL 错误）按现有 500 返回，不假报 200；已 kill 的进程对应 step 可能仍是 `running`，由用户重试或服务重启恢复收敛。写库失败时不得清理该 step 的结果目录；`.main-*` / `.origin-*` 不因强制终止流程主动删除，`execute` 返回时仍可按正常路径清理。

#### 5.5.4 普通终止与强制终止的互斥

- `force_inflight` 非空：普通终止返回 `409 FORCE_TERMINATE_IN_PROGRESS`，避免与强杀并发。
- `force_pending=true` 且 Run 仍 active：普通终止同样拒绝，要求重试强制终止。
- 强制终止成功后 Run 终态，普通终止返回现有 `400 VALIDATION_ERROR`。

### 5.6 `resource/ui/index.html`

#### 5.6.1 终止弹窗结构

```html
<div class="modal-foot terminate-foot">
  <button id="forceTerminateBtn" class="btn btn-danger btn-force-solid"
          onclick="openForceTerminate(currentActionRunId)">强制终止</button>
  <div class="terminate-foot-right">
    <button id="normalTerminateBtn" class="btn" onclick="doTerminate()">确认终止</button>
    <button class="btn" onclick="closeModal('terminateModal')">取消</button>
  </div>
</div>
```

样式：

```css
.terminate-foot { justify-content: space-between; }
.terminate-foot-right { display: flex; gap: 8px; }
.btn-force-solid {
  color: #fff;
  background: var(--failed);
  border-color: var(--failed);
}
.btn-force-solid:hover { background: #b91c1c; }
.btn-force-solid:disabled { opacity: .45; cursor: not-allowed; }
```

- “强制终止”靠左，唯一红色实心按钮。
- “确认终止”“取消”靠右，确认终止在前。
- “确认终止”使用中性 `btn`，不再与强制终止同时红色。
- 正文保留普通终止说明，并增加强制终止说明：普通终止等待在跑 OP 收敛；强制终止立即 kill 进程树、取消所有 waiting step，不可撤销。

#### 5.6.2 强制终止二次确认弹窗

新增独立 `#forceTerminateModal`，不复用普通弹窗：

- 标题：`确认强制终止`
- 正文：说明 kill 进程树、取消 waiting、Run 立即 `cancelled`、不可撤销。
- 输入框：`#forceConfirmInput`，placeholder `请输入 YES 确认`。
- 确认按钮：`#forceConfirmBtn`，初始 `disabled`。
- 取消按钮：`#forceCancelBtn`，请求期间与确认按钮一起禁用。
- 底部：`[取消] [确认强制终止]`。
- `#forceConfirmBtn` 仅在 `input.value.trim() === 'YES'` 时启用。
- 允许粘贴；不做大小写转换、不做拼写容错。
- 弹窗 DOM 放在 `#terminateModal` 之后，默认同层级后绘制；必要时 `#forceTerminateModal { z-index: 55; }`。
- 从普通终止弹窗打开时，不关闭 `#terminateModal`；取消二次确认后仍回到普通弹窗。
- 从 `terminating` 直接打开时，不存在普通弹窗，取消后回到页面。

#### 5.6.3 入口与函数

| 函数 | 职责 |
| --- | --- |
| `openTerminate(runId)` | 仅 `running` 使用；不再对 OP running alert；设置 `currentActionRunId`；按条件禁用 `#normalTerminateBtn` |
| `openForceTerminate(runId)` | 设置 `currentActionRunId`，清空输入，禁用确认，打开 `#forceTerminateModal` |
| `openTerminatingForce(runId)` | `terminating` 列表/详情直接打开强制确认 |
| `syncForceConfirm()` | 根据输入值启用/禁用确认按钮 |
| `doTerminate()` | 普通终止，不带请求体；提交前再次检查 target=OP 且 step running，命中则阻止 |
| `doForceTerminate()` | 校验 `YES`，发送 `{"force":true}`，成功后关闭强制确认与仍打开的普通弹窗并刷新；失败保留页面 |

入口规则：

- 列表 `running`：显示红色“终止”，点击 `openTerminate`。
- 列表 `terminating`：显示红色“强制终止”，点击 `openTerminatingForce`。
- Workflow 详情 `running`：头部“终止”打开普通弹窗。
- Workflow 详情 `terminating`：头部“强制终止”直接打开二次确认。
- OP 详情：头部 `#opActionButtons` 按当前 Run 状态渲染，`running` 显示“终止”、`terminating` 显示“强制终止”，其余隐藏；复用同一组 `openTerminate/openTerminatingForce`。
- target=OP 且 step running：普通弹窗中 `#normalTerminateBtn` 置灰，title 为“OP 正在运行，请使用强制终止”；`#forceTerminateBtn` 可用。
- `waiting/success/failed/timeout/cancelled`：不显示终止/强制终止。

#### 5.6.4 请求与状态

- 普通终止：`mockFetch('/api/runs/' + runId + '/terminate', { method: 'POST' })`。
- 强制终止：`mockFetch(..., { method: 'POST', body: { force: true } })`。
- 强制终止请求发出后禁用 `#forceConfirmBtn` 与 `#forceCancelBtn`，按钮文案改为“终止中…”；响应后恢复。
- 成功：`closeModal('forceTerminateModal')`、`closeModal('terminateModal')`、`closeView()`、`refreshRuns()`。
- 失败：`alert(errorText(res))`、关闭 `#forceTerminateModal`（从普通弹窗进入时保留 `#terminateModal`）、`refreshRuns()`；不关闭详情，不把失败当成功，用户可再次打开强制确认重试。

### 5.7 `src/daemon.rs` 启动顺序

调整为：

```text
executor::set_run_dir
scripts::ensure_scripts
构造 App
engine::recover_stale_runs(&app).await?
executor::cleanup_stale_result_dirs(&run_dir)
engine::spawn_scheduler(app.clone())
build_router / axum::serve
```

`recover_stale_runs`：

1. `process::cleanup_startup(&app.run_dir).await`：kill 遗留注册进程，失败只记日志。
2. `repo::active_runs` 查询全部 `running/terminating` Run。
3. 对每个 Run 调用 `repo::cancel_run_immediately(..., "服务重启自动终止", &HashMap::new())`。
4. 记录汇总日志：`killed / already_exited / failed / runs_cancelled`。
5. 进程 kill 失败不阻塞启动；数据库事务失败返回错误并阻止启动，避免遗留 active Run 继续占用并发名额。
6. 本次启动恢复不读取结果目录、不回写部分输出，也不扫描 workspace 下的 `.main-*` / `.origin-*`；`cleanup_stale_result_dirs` 仍只清理 `.ai_auto_result-*`。workspace 残留扫描作为后续优化，不阻塞本需求上线。

## 6. 关键流程与时序

### 6.1 手工强制终止成功

```plantuml
@startuml
actor User
participant "UI" as UI
participant "API run_terminate" as API
participant "App/LiveRun" as App
participant "Repo" as Repo
participant "Process" as Proc
participant "Executor" as Exec
participant "OS" as OS

User -> UI: 输入 YES，点击确认强制终止
UI -> API: POST /terminate {"force":true}
API -> App: begin_force 占位（force_inflight）
App --> API: true
API -> App: dispatch_gate.write()
API -> App: 重读 Run 为 active
API -> App: arm_force(runId)（pending → cancel）
API -> Repo: cancel_waiting_steps(runId)
API -> Repo: 查询 running steps
loop 每个 running step
  API -> Proc: 读取注册文件 + 校验身份
  Proc -> OS: kill 进程树/进程组
  OS --> Proc: 已退出
  Proc --> API: Killed/AlreadyExited
  API -> Exec: read_partial_output(execId)
  Exec --> API: stdout/stderr
end
API -> Repo: cancel_run_immediately(runId, "强制终止", outputs)
Repo --> API: true
API -> Exec: cleanup_result_dir(ids) + cleanup_exec_files(workspace, execId)
API -> App: end_force；移除 live
API --> UI: 200 {"ok":true}
UI -> UI: 关闭弹窗、退出详情、刷新列表
@enduml
```

### 6.2 手工强制终止部分失败

```plantuml
@startuml
participant "API" as API
participant "Repo" as Repo
participant "Process" as Proc
participant "Executor" as Exec
participant "Engine" as Engine

API -> Repo: cancel_waiting_steps
API -> Proc: kill 全部 running
Proc --> API: step A Killed，step B Failed
API -> Exec: read_partial_output(A)
Exec --> API: A 的 stdout/stderr
API -> Repo: cancel_steps([A], "强制终止", outputs)
Repo --> API: true
API -> Exec: cleanup_result_dir(A.ids) + cleanup_exec_files(workspace, A)
Note over API: B 的文件与输出保留
alt target=Workflow
  API -> Repo: set_run_terminating_if_running
else target=OP
  API -> Repo: 保持 running
end
API --> API: 返回 409 FORCE_TERMINATE_FAILED
Engine -> Engine: 见 force_pending，只退出，不落终态
@enduml
```

### 6.3 服务重启自动终止

```plantuml
@startuml
participant "daemon" as Daemon
participant "Engine" as Engine
participant "Process" as Proc
participant "Repo" as Repo

Daemon -> Engine: recover_stale_runs(app)
Engine -> Proc: cleanup_startup(runDir)
Proc -> Proc: 扫描 .ai_auto_proc，校验身份，kill
Engine -> Repo: active_runs()
loop 每个 running/terminating Run
  Engine -> Repo: cancel_run_immediately(runId, "服务重启自动终止", 空 outputs)
end
Engine --> Daemon: RecoverySummary
Daemon -> Daemon: cleanup_stale_result_dirs
Daemon -> Daemon: spawn_scheduler
@enduml
```

## 7. 接口与数据契约

### 7.1 HTTP API

`POST /api/runs/{runId}/terminate`

请求：

| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `force` | bool | 否 | false | true 走强制终止；非布尔 400 |

响应：

- 成功：`200 {"ok":true}`
- 不存在：`404 RUN_NOT_FOUND`
- 终态：`400 VALIDATION_ERROR`
- 普通终止 target=OP 且 step running：`409 RUN_NOT_TERMINABLE`
- 强制失败：`409 FORCE_TERMINATE_FAILED`，含 `details.failedSteps`
- 强制并发：`409 FORCE_TERMINATE_IN_PROGRESS`

### 7.2 进程注册文件

- 路径：`<runDir>/.ai_auto_proc/<execId>.json`
- 编码：UTF-8 无 BOM；内容为单行 JSON。
- 权限：与 runDir 一致；不额外做跨用户隔离。
- 生命周期：spawn 成功后写入；进程正常/失败/超时/强杀退出后删除；启动扫描清理遗留。

### 7.3 Repo 契约

- `cancel_run_immediately` 是手工强杀成功与启动恢复的唯一 Run 级收敛入口；手工强杀必须传入 `outputs`，启动恢复传空 map。
- `cancel_steps` 只用于手工强杀失败的部分收敛，不改 Run；只接收已确认退出的 step 及其输出。
- `finish_step` / `finalize_run` 的条件更新是迟到回调抑制的最后一道数据库防线。
- `insert_step_if_run_active` 与 `start_step` 是 Engine 侧防止强杀后新步骤启动的数据库防线。

### 7.4 workspace 临时文件生命周期

| 文件 | 位置 | 创建 | 正常清理 | 强制终止清理 |
| --- | --- | --- | --- | --- |
| `.main-<execId>-<opId>.<ext>` | 用户 workspace | `execute` 启动前 | `execute` 返回前 | kill 确认退出后可由 `execute` 或强制终止处理器按 `execId` 幂等清理 |
| `.origin-<execId>-<opId>.prompt` | 用户 workspace | prompt 模式启动前 | `execute` 返回前 | kill 确认退出后可由 `execute` 或强制终止处理器按 `execId` 幂等清理 |
| `.ai_auto_result-<execId>/` 下的 `stdout`、`stderr`、`rc`、`outputs.json` | `<runDir>` | `execute` 启动前 | Engine / client_test 清理结果目录 | 读取完输出且写库成功后由强制终止处理器清理；失败 step 仍 running 时保留 |

- `.main-*` / `.origin-*` 不移动、不改名，保持用户脚本的 workspace 语义。
- 强制终止只删除本次 `execId` 前缀的文件；失败 step 仍 running 时，其 `.main/.origin`、结果目录与输出保留，强制终止不主动删除。
- 启动时不扫描 workspace；`.ai_auto_result-*` 仍由 `cleanup_stale_result_dirs` 清理。

## 8. 数据模型与存储

### 8.1 数据库

不新增表、字段或索引。复用：

- `job_runs.status`
- `job_runs.terminated_by`
- `job_runs.finished_at_ms/duration_ms`
- `job_runs.timeout_step_id/timeout_op_name`
- `step_records.status`
- `step_records.error`
- `step_records.raw_output`
- `step_records.finished_at_ms/duration_ms`
- `step_records.timed_out`

### 8.2 事务边界

- 强制终止成功：`cancel_run_immediately` 单事务完成 step（含 `raw_output/error`）与 Run 收敛；提交成功后再清理结果目录；`.main/.origin` 允许由 `execute` 返回时先行清理，强制终止处理器再按 `execId` 幂等清理。
- 强制终止失败：`cancel_steps` 单事务更新已 kill 的 step（含部分输出）；Run 状态更新单独执行；只清理已成功落库的 step 文件。
- 启动恢复：每个 Run 一个事务；任一事务失败返回错误并阻止启动，避免遗留 active Run 继续占用并发名额；进程 kill 失败只记日志。
- Engine 写终态：条件 UPDATE（Run 终态 + waiting 取消），依赖 SQL WHERE 保证幂等。

## 9. 技术选型与理由

| 决策 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 进程注册载体 | runDir 注册文件 | 避免 schema 迁移；与结果目录同生命周期；启动扫描简单 | 数据库 PID 字段：需要迁移、跨平台字段语义复杂 |
| Linux 进程组 | `process_group(0)` + 负 PGID kill | 覆盖孙进程；标准库即可设置；kill 用 libc 可靠 | 只 kill 父进程：留下孙进程 |
| Windows 进程树 | `taskkill /T /F` | 系统自带；包装脚本等待子进程，树完整；身份探测只用轻量 WinAPI | Job Object：额外封装，当前收益不足 |
| Windows 身份 | `windows-sys` 的 `OpenProcess` + `GetExitCodeProcess` + `GetProcessTimes` | 先排除已退出句柄，再用 creation time 防 PID 复用；不给每个 step 增加 PowerShell 启动开销 | PowerShell/CIM：冷启动数百毫秒到数秒 |
| 身份校验 | starttime + cmdline（Linux）；exit code + creation time（Windows） | 防止 PID 复用误杀，也避免已退出进程被误判存活 | 只凭 PID：可能杀错进程 |
| 迟到回调抑制 | `force_pending` + SQL 条件更新 | 内存闸门负责流程，数据库负责最终一致性 | 只靠内存：进程/任务重启或竞态会覆盖 |
| 部分输出保留 | kill 后读结果目录，写 `raw_output` + `error` | 不丢半截执行结果；沿用现有字段，无需迁移 | 只写 `error='强制终止'`：用户看不到已产生输出 |
| workspace 临时文件清理 | 程序按 `execId` 前缀删除 `.main-*` / `.origin-*` | 不改变脚本工作目录；不依赖脚本自身清理 | 移到结果目录：破坏 workspace 语义 |
| 启动扫描 workspace 残留 | 本次不做 | 强制终止清理已覆盖主要残留；正常重启很少发生在任务运行中 | 启动全量扫描：可能误删用户文件，风险高 |
| API 失败码 | 409 `FORCE_TERMINATE_FAILED` | 与“资源当前状态冲突”语义一致；proposal 建议 409 | 500：表示服务错误，不符合业务冲突 |

## 10. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| 注册文件缺失，step 仍 running | 等待最多 1.5s 重读；仍缺失则记 `PROCESS_NOT_FOUND`，强制终止失败，不假收敛 |
| 注册文件身份不匹配 | 视为原进程已退出，删除文件，不 kill |
| 身份探测失败 | 记 `PROBE_FAILED`，不 kill；手工强杀失败，启动恢复保留记录重试 |
| 注册 identity 为空 | 记 `IDENTITY_UNKNOWN`，不 kill；手工强杀失败，启动恢复只清理记录 |
| kill 超时 | 记 `KILL_TIMEOUT`，不落 Run 终态，可重试 |
| 权限不足 | 记 `PERMISSION_DENIED`，不落 Run 终态 |
| 部分 step kill 成功 | 成功 step 落 `cancelled` 并回写部分输出；清理成功 step 的结果目录与 `.main/.origin`；失败 step 保留文件；waiting 已取消；Run 按 target 保持 running/terminating |
| stdout/stderr 读取为空或文件缺失 | 按空串处理；`error` 仍写“强制终止”，不因读取失败把 kill 判为失败 |
| 强制终止清理结果目录或 `.main/.origin` 失败 | 记日志，不回滚取消；残留文件保留供后续人工清理 |
| 写库失败 | 返回 500；不清理结果目录，保留输出文件供重试重新读取；`.main/.origin` 不因强制终止流程主动删除 |
| 强制终止并发 | 后到请求返回 `409 FORCE_TERMINATE_IN_PROGRESS` |
| 普通终止与强制终止并发 | 普通终止检查 `force_inflight/force_pending`，返回 409 |
| 启动恢复 kill 失败 | 只记日志，仍收敛 Run，避免阻塞队列 |
| 启动恢复 DB 失败 | 返回错误，阻止启动，避免 active Run 继续占用并发名额 |
| Engine 迟到完成 | `force_pending` 跳过落库；SQL 条件更新兜底 |
| UI 重复点击 | 请求期间禁用确认/取消按钮，按钮文案“终止中…” |

## 11. 性能与容量

- 进程身份探测是本地系统调用（Linux `/proc`、Windows `OpenProcess/GetExitCodeProcess/GetProcessTimes`），耗时为毫秒级；kill 确认每次最多 3 秒；多个 running step 并行，API 总等待约 `1.5s 注册等待 + 3 秒 kill`，不随进程数线性增长。
- 强制终止只查询当前 Run 的 step，走 `idx_steps_run`；Run 更新走主键。
- 每个被 kill 的 step 只读一次结果目录的 stdout/stderr，文件通常很小；读取失败不重试，避免拖长强制终止响应。
- 启动恢复按 Run 串行事务，进程 kill 并行；Run 数量通常远小于 step 数量。
- 不引入新的轮询或定时器；UI 仍使用现有运行列表刷新。
- 进程注册文件很小，单次写入为一次临时文件 + rename，不进入热路径。

## 12. 安全与权限

- 不改变现有本地 API 的认证/授权模型；强制终止仍是本机 daemon 的受信接口。
- 进程 kill 前必须同时满足：
  - 注册文件中的 `execId` 与当前 step 四元组一致；
  - 实际进程 identity 与注册值一致；
  - Linux 还要求实际命令行包含 `execId`；Windows 以 exit code + creation time 为身份，不要求 cmdline。
- 注册文件路径只由已校验的 `execId` 生成，不接受用户传入路径。
- 启动扫描遇到无效/无法验证的注册文件只删除或记日志，不 kill。
- 强制终止的二次确认 `YES` 是 UI 防误触，不是 API 安全边界；API 调用方仍需受信。

## 13. 兼容性与迁移

- `force` 为可选参数；现有普通终止调用方不需要改。
- 不新增数据库字段，不需要数据迁移。
- 现有终态拒绝保持 `400 VALIDATION_ERROR`；本次不改变普通终止的成功/失败结构。
- 旧版本回滚：
  - 停服后回滚二进制/UI；
  - `.ai_auto_proc` 目录可保留，旧版本不读取；如需彻底清理，停机后删除该目录；
  - 回滚前应先停服，避免旧版本不执行启动恢复而留下孤儿进程。
- 升级后首次启动会按新逻辑收敛上次遗留的 `running/terminating` Run，属于预期行为。

## 14. 可测性与可观测性

### 14.1 日志

- 强制终止：`[force] run_id=... step_id=... pid=... action=kill result=...`
- 部分失败：`[force] run_id=... failed_steps=...`
- 启动恢复：`[recover] killed=... already_exited=... failed=... runs_cancelled=...`
- 注册失败：`[process] register failed exec_id=... pid=... error=...`

### 14.2 可测切入点

- `process::probe_identity` / `process::kill_tree` 可单测。
- `repo::cancel_run_immediately` / `cancel_steps` / 条件更新可 repo 单测。
- API 可用 axum router 集成测试。
- UI 可用现有 Python Playwright 用例。
- 进程树测试用可控的 bash/powershell 脚本：父进程启动子进程，子进程写心跳文件；强杀后断言心跳停止且进程不存在。

## 15. 风险与待确认项

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| Windows 进程脱离父子树 | 孙进程残留 | 包装脚本等待子进程；`taskkill /T`；若包装脚本已先退出，`taskkill` 找不到父进程，此时不宣称树已清理，由日志/测试暴露 |
| 注册与启动窗口 | 强杀时找不到注册文件 | 1.5s 重读；仍缺失则失败可重试，不假收敛 |
| 部分 kill 失败 | Run 处于 running/terminating 中间态 | 已 kill step 落 cancelled；waiting 已取消；仅重试剩余 running |
| PID 复用 | 误杀无关进程 | identity 校验；Linux 再加 cmdline execId |
| Windows 身份探测失败 | `OpenProcess`/`GetExitCodeProcess`/`GetProcessTimes` 因权限或系统错误失败 | 返回 `PROBE_FAILED`；失败即报错不 kill；启动恢复保留记录重试 |
| 条件更新影响既有逻辑 | 普通完成/终止行为变化 | 仅允许非终态写入；补回归用例 |
| 强制终止与普通终止并发 | 状态竞争 | `force_inflight/force_pending` 拒绝普通终止 |
| 启动恢复 DB 失败 | 服务不可用 | 返回错误阻止启动，避免 active Run 继续占用名额 |

无阻塞性待确认项。

## 16. 追溯关系

| Proposal 目标/验收 | 设计承接 |
| --- | --- |
| 目标 1、验收 1 | 5.6.1 弹窗布局 |
| 目标 2、验收 2/3 | 5.6.2 二次确认、5.6.3 函数 |
| 目标 3、验收 5/6/7/8 | 5.3 闸门、5.4 事务、5.5.3 强制流程、5.1 kill |
| 目标 4、验收 4 | 5.5.1/5.5.2 API 参数与分支 |
| 目标 5、验收 6 | 5.4 `cancel_run_immediately`、5.1 注册 |
| 目标 6、验收 13/14/15 | 5.1.4 启动扫描、5.7 启动恢复 |
| 验收 9 | 5.5.2 force 分支前置、5.5.3 升级 |
| 验收 10 | 5.5.3 失败响应、5.4 `cancel_steps` |
| 验收 11 | 5.3.3/5.3.4 `force_pending`、5.4 条件更新 |
| 验收 12 | 5.4 `cancel_run_immediately`、5.7 启动恢复 |
| 验收 16 | 5.1.3 Windows/Linux kill |
| 验收 17 | 5.6.3 入口规则 |
| 验收 18 | 5.5.2 普通分支保持、14.2 回归 |
| 验收 19 | 5.2.3、5.2.4、5.4、5.5.3 |
| 验收 20 | 5.2.3、5.2.4、5.3.3、5.3.4、5.5.3、7.4 |
| 验收 21 | 5.2.3、7.4 |

## 补充（2026-12-09）

本节为增量索引；新增设计已并入前文对应章节，不重复正文。

- [新增] 5.2.4：`CapturedOutput`、`cleanup_exec_files`、`read_partial_output`、`compose_cancel_error`，以及 `execute` 全返回路径清理。
- [新增] 5.4：`CancelOutput`；`cancel_steps` / `cancel_run_immediately` 增加 `outputs`，回写 `raw_output/error`。
- [新增] 5.5.3：强制终止在 kill 确认后读取结果目录，写库成功后再清理结果目录；`.main/.origin` 由执行器或处理器按 `execId` 幂等清理。
- [新增] 5.3.3 / 5.3.4：Engine 在 `force_pending` 或 `finish_step=0` 时不提前清理结果目录。
- [新增] 7.4 / 8.2：workspace 临时文件生命周期、事务后清理边界。
- [新增] 16 追溯：验收 19 由 5.2.3/5.2.4/5.4/5.5.3 承接；验收 20/21 由 5.2.4/5.3.3/5.3.4/7.4 承接。

待确认：无。
