# CLI 新增子命令 —— 技术设计

## 1. 设计目标与约束

### 1.1 技术目标

在现有 `start / status / version` 之上，增加一套通过 HTTP API 管理 daemon 的 CLI：

- 按 `client / op / workflow / job / runs` 五组提供列表、详情、执行、启停、导入导出和运行控制命令。
- 所有业务读写都走现有后端接口，CLI 不打开 SQLite、不引用 `repo` 层。
- 所有实体引用支持“名称 / ID / 序号”；Run 引用支持“runId / 序号”；序号来自上一次对应 `list` 落盘的快照文件。
- 同一资源的列表与序号解析用操作系统文件锁串行化，不同资源可并行。
- 列表默认表格，详情默认 JSON，查询命令支持 `--format json|yaml`。
- 增加 `daemon.json` 实例发现、单实例校验和可控优雅退出。
- 增加 Windows 服务安装、卸载和 SCM 入口。
- 在项目 `skills/ai-automation-cli/` 提供 CLI 使用 Skill，固定可执行文件解析顺序和命令用法。
- CLI 的网络、快照、锁、输出、错误码均可独立测试。

### 1.2 既有约束

- 单机 daemon，单二进制交付；Windows 为本期验收平台，Linux systemd 不在本期范围。
- 不新增数据库表、字段或迁移；不改变现有 API 路径、请求体和响应结构。
- 不新增 Client / OP / Workflow / Job 的创建、修改、删除命令。
- 不提供从失败步骤重试；只做整条 Run 重跑。
- 前端页面不改。
- 继续使用现有依赖：`clap`、`reqwest`、`serde_json`、`serde_yaml`、`tokio`、`windows-service`、`windows-sys`。
- 单函数体不超过 120 行；`.rs` / `.md` 使用 UTF-8 无 BOM + LF。
- Skill 是调用说明，不是运行时依赖；CLI 启动和业务逻辑不得读取 `skills/`。
- 修改完成后不自行 `git add/commit/push`。

## 2. 术语与口径

| 术语 | 技术口径 |
| --- | --- |
| 资源引用 | `<名称|ID|序号>`；Client、OP、Workflow、Job 的 `get/run/enable/disable/export` 与 `op run --client` 共用 |
| 序号 | 上一次对应 `list` 快照中的位置，1 起，仅在该快照的筛选结果内有效 |
| 列表快照 | `<runDir>/.cli-temp/<kind>-list.json`，保存筛选后的完整结果索引 |
| 资源锁 | `<runDir>/.cli-temp/<kind>-list.lock`，OS 文件锁，保护同资源快照读写 |
| 普通终止 | `POST /api/runs/{runId}/terminate`，`force=false` |
| 强制终止 | 同一接口 `force=true`，杀死在跑 OP 进程树并立即收敛 |
| 等待终态 | 轮询 `GET /api/runs/{runId}/status`，直到 `success / failed / timeout / cancelled` |
| 服务模式 | 由 SCM 启动的 `service` 子命令，内部复用 daemon 启动与退出逻辑 |

口径：

- 实体列表顺序沿用后端：`created_at_ms DESC`；Run 列表沿用 `COALESCE(started_at_ms, created_at_ms) DESC`。
- 序号是“筛选后的完整结果”中的位置，不是筛选前全量排名；翻页不改变序号。
- 快照只保存列表摘要，不保存 Run 的 `steps`、`inputs`、`outputs`、`rawOutput`。
- 快照的 `baseUrl` 必须与本次实际连接地址完全一致，否则拒绝使用。
- 实体引用：纯数字且长度小于 32 视为序号；32 位十六进制视为 ID；其他字符串先按名称匹配，再按 ID 兜底。Run 引用只接受纯数字序号或 32 位十六进制 runId，不按名称解析。
- 纯数字名称与序号冲突时，名称无法直接使用，必须改用 ID。

## 3. 现状核对与设计边界

### 3.1 现状事实

- `src/main.rs` 使用 `#[tokio::main]`，`Cli` 只有 `run_dir / port / host / static_dir` 四个全局参数；`Command` 只有 `Start / Status / Version`，`Start` 带 `alias = "run"`。
- `print_remote_json` 只支持 GET，固定输出 pretty JSON；`Status` / `Version` 各自用 `ClientArgs.base_url`，默认 `http://127.0.0.1:7878`。
- `run_daemon` 负责建目录、初始化日志、建库、执行 schema 与存量迁移、加载设置、还原脚本、构造 `App`、恢复遗留 Run、启动调度器、绑定端口、启动 axum。
- `engine::App` 字段为 `db / settings / run_dir / static_dir / live / force_inflight / started_at`；`spawn_scheduler` 是无限循环，只有 1 秒 `sleep`，没有退出分支。
- `engine::recover_stale_runs` 已存在，启动时收敛遗留 `running/terminating`。
- `process::probe_identity` 已存在：Windows 返回进程创建时间 identity；Unix 读 `/proc/<pid>/stat` 与 `cmdline`。
- `api::build_router` 已提供本设计需要的全部路由；列表统一返回 `{items,total,page,pageSize}`，错误统一 `{"error":{code,message}}`。
- `repo::list_clients / list_ops_summary / list_workflows_summary / list_jobs_summary / list_runs` 已提供列表所需字段；`run_json` 返回完整 Run，`step_json` 返回步骤字段。
- `Cargo.toml` 已声明 `windows-service = "0.8"`，但初始代码未使用；实现后 `windows-sys` 启用了服务、文件锁、原子写、事件日志和注册表所需 features。
- `src/tests/main.rs` 覆盖 `dirs_home` 的默认运行目录推导。

### 3.2 设计边界

- 快照是本地缓存，不是事实来源；真实对象仍以后端为准。
- 序号解析不调用实时列表；快照缺失或损坏不回退。
- 锁只保护快照文件；HTTP 请求和业务执行不持锁。
- `list` 在锁内完成拉取、筛选、写盘和生成输出字符串，锁外只做终端打印。
- `daemon.json` 不是单实例的唯一依据；`daemon.lock` 才是。`daemon.json` 只用于端口发现。
- Windows 服务安装/卸载不删除运行目录；`uninstall-service` 不删配置、数据库、日志。
- `runs export` 由后端写文件；使用 `--base-url` 连接远程实例时，文件落在后端机器。
- 不实现远程文件下载、shell 补全、交互式 REPL。
- Linux 只保证代码可编译；systemd 与 Linux 锁验收记为遗留事务。

## 4. 总体架构

### 4.1 分层与依赖方向

```text
main.rs（同步入口）
├─ install-service / uninstall-service / service
│  └─ service.rs → windows-service / SCM
└─ 其他命令
   └─ tokio runtime
      ├─ cli/mod.rs（clap 命令树、调度）
      │  ├─ cli/http.rs ──────────────→ 后端 HTTP API
      │  ├─ cli/snapshot.rs ──────────→ <runDir>/.cli-temp
      │  ├─ cli/resolve.rs ───────────→ snapshot + http
      │  ├─ cli/output.rs
      │  └─ cli/commands/{entity,runs}.rs
      ├─ daemon.rs ───────────────────→ engine / instance / api
      └─ status / version ────────────→ cli/http.rs
```

依赖方向：

- `cli::commands` 依赖 `cli::http`、`cli::snapshot`、`cli::resolve`、`cli::output`、`cli::error`。
- `cli::resolve` 依赖 `cli::snapshot` 与 `cli::http`。
- `cli::snapshot` 依赖 `lock`、`fsutil`，不依赖 `api` / `repo`。
- `daemon` 依赖 `engine`、`instance`、`api`、`settings`、`executor`、`scripts`。
- `engine` 增加 `shutdown` 字段，不依赖 `cli`。
- `service` 依赖 `daemon`、`instance`、`windows-service`、`windows-sys`；事件日志在同一模块内。
- `api` / `repo` 不依赖 CLI 模块。

### 4.2 新增模块

| 模块 | 职责 |
| --- | --- |
| `src/cli/mod.rs` | `Cli`、`Command`、全局参数、子命令参数、总调度 |
| `src/cli/error.rs` | `CliError`、退出码映射、统一错误输出 |
| `src/cli/http.rs` | `ApiClient`、base URL 解析、GET/POST、错误响应解析 |
| `src/cli/output.rs` | 表格、JSON、YAML 输出，时间/耗时格式化 |
| `src/cli/snapshot.rs` | 快照结构、原子写、资源锁封装、序号读取 |
| `src/cli/resolve.rs` | 名称/ID/序号解析、Run 与 Node 定位 |
| `src/cli/commands/entity.rs` | Client/OP/Workflow/Job 通用 list/get/import/export/run |
| `src/cli/commands/runs.rs` | runs list/get/rerun/terminate/export |
| `src/lock.rs` | 跨平台 OS 文件锁，供快照锁与实例锁复用 |
| `skills/ai-automation-cli/SKILL.md` | CLI 使用说明、可执行文件解析顺序、命令示例与错误码 |
| `src/fsutil.rs` | 原子写文件，供快照与 `daemon.json` 复用 |
| `src/instance.rs` | `daemon.json`、`daemon.lock`、PID 映像校验 |
| `src/daemon.rs` | daemon 启动、建库、恢复、监听、优雅退出 |
| `src/service.rs` | Windows 服务安装、卸载、SCM 入口、事件日志，非 Windows 空实现 |

### 4.3 启动与服务入口

`main` 改为同步函数，避免 Windows 服务分发器运行在 Tokio 运行时内：

```rust
fn main() {
    let cli = cli::Cli::parse();
    if let Err(e) = cli::run(cli.global, cli.command) {
        eprintln!("{}", e.render());
        std::process::exit(e.code);
    }
}
```

- `cli::run` 对 `install-service / uninstall-service / service` 同步分派；其余命令在函数内创建 Tokio runtime 后执行。
- `status / version` 仍走 HTTP，不启动 daemon。
- `service` 在 Windows 上调用 `service_dispatcher::start`，由 SCM 回调进入；非 Windows 返回退出码 `6`。
- `install-service / uninstall-service` 同步执行，不创建 Tokio runtime。
- 无子命令等价于 `start`。

## 5. 模块划分与职责

### 5.1 `src/cli/mod.rs`

clap 命令树：

```rust
#[derive(Parser)]
#[command(name = "ai-automation", version, about = "AI Automation 命令行管理工具")]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Args)]
pub struct GlobalArgs {
    #[arg(short = 'c', long = "run-dir", global = true)]
    pub run_dir: Option<PathBuf>,
    #[arg(long = "base-url", global = true)]
    pub base_url: Option<String>,
    #[arg(long = "port", global = true)]
    pub port: Option<u16>,
    #[arg(long = "host", global = true)]
    pub host: Option<String>,
    #[arg(long = "static", global = true)]
    pub static_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    Start,
    Status,
    Version,
    InstallService(ServiceInstallArgs),
    UninstallService(ServiceNameArgs),
    Service(ServiceRunArgs),
    Client(ClientCmd),
    Op(OpCmd),
    Workflow(WorkflowCmd),
    Job(JobCmd),
    Runs(RunsCmd),
}
```

约束：

- `host / port / static` 为 `Option`，由 `daemon` 在启动时填默认值；`install-service / service` 另有同名局部参数，便于写入服务 ImagePath。
- 移除 `Start` 的 `alias = "run"`，避免与“执行”语义冲突。
- `--base-url` 提升为全局参数；放在子命令后仍可解析。
- `status / version` 不定义额外参数，使用全局连接参数。
- `client / op / workflow / job` 的 `get/export/run/enable/disable` 共用 `<名称|ID|序号>` 位置参数。
- `runs` 的 `get/rerun/terminate` 共用 `<runId|序号>`；`--node` 只接受 `stepId`。
- `list` 的 `--format` 使用 `ValueEnum`：`table`（默认）/`json`/`yaml`；`get` 使用 `json`（默认）/`yaml`。
- `op run / workflow run` 的 `--inputs` 与 `--inputs-file` 用 `conflicts_with` 互斥；`--inputs-file` 接收完整 JSON 文件路径。
- `runs terminate --force` 与 `--yes` 不互斥，`--force` 优先。

`cli::run` 负责：

```rust
pub fn run(global: GlobalArgs, command: Option<Command>) -> CliResult<()>;
```

1. 服务命令同步分派；其余命令创建 Tokio runtime 并进入 `run_async`。
2. 解析 base URL（`status/version` 允许兜底）。
3. 构造 `ApiClient`。
4. 按 `Command` 分派到 `commands::entity` / `commands::runs` / `status` / `version`。
5. 统一把 `CliError` 返回给 `main`。

### 5.2 `src/cli/error.rs`

```rust
pub struct CliError {
    pub code: i32,
    pub kind: String,
    pub message: String,
}
```

`code` 在构造时一次确定，`main` 直接 `exit(code)`；`kind` 仅用于错误前缀，后端返回的 `error.code` 原样写入 `kind`，不得改写或丢弃，未知 code 也照常展示。构造函数与退出码：

| 构造函数 | kind | 退出码 |
| --- | --- | --- |
| `usage` | `USAGE` | 2 |
| `general` / `io` | `ERROR` / `IO_ERROR` | 1 |
| `not_found` | `NOT_FOUND` | 7 |
| `conflict` / `validation` | `CONFLICT` / `VALIDATION_ERROR` | 8 |
| `no_daemon` | `DAEMON_NOT_FOUND` | 3 |
| `wait_failed` | `RUN_FAILED` | 4 |
| `start_failed` | `START_FAILED` | 5 |
| `service_failed` | `SERVICE_ERROR` | 6 |
| `snapshot_missing` | `SNAPSHOT_MISSING` | 2 |
| `snapshot_corrupt` | `SNAPSHOT_CORRUPT` | 1 |
| `new(8, "BASE_URL_MISMATCH", ...)` | `BASE_URL_MISMATCH` | 8 |

HTTP 状态映射在 `http.rs` 构造 `CliError` 时完成，`error.rs` 只负责错误展示与退出码。

### 5.3 `src/cli/http.rs`

```rust
pub struct ApiClient {
    base: String,
    http: reqwest::Client,
}

impl ApiClient {
    pub fn new(base: impl Into<String>) -> Result<Self, CliError>;
    pub fn base(&self) -> &str;
    pub async fn get(&self, path: &str) -> Result<Value, CliError>;
    pub async fn post(&self, path: &str, body: Value) -> Result<Value, CliError>;
}
```

- `reqwest::Client` 超时 120 秒；连接失败映射 `no_daemon`（3），请求超时映射通用错误（1），二者不混用。
- 请求头 `Accept: application/json`；POST 使用 `application/json`。
- 非 2xx 时读取 `{"error":{code,message}}`；解析失败时用状态码和响应文本。
- 状态映射：`404 → 7`；`400/409/422 → 8`；`5xx → 1`；其他非 2xx → `1`。
- 响应必须是 JSON；非 2xx 且响应不是合法 JSON 时保留 HTTP 状态与文本摘要。

base URL 解析由 `cli/mod.rs::base_url` 实现：

```rust
pub fn base_url(global: &GlobalArgs, fallback: bool) -> CliResult<String>;
```

规则：

1. `explicit` 非空：trim 末尾 `/`，直接返回。
2. 读取 `<run_dir>/daemon.json`；文件缺失、损坏、PID 不存在、PID 映像不是 `ai-automation`，或 `daemon.lock` 未被占用时视为未发现。
3. 发现时返回 `http://<host>:<port>`；`host` 为 `0.0.0.0` / `::` 时替换为 `127.0.0.1`。
4. `allow_fallback=true`（仅 `status/version`）返回 `http://127.0.0.1:7878`。
5. 其他命令返回 `Unavailable`，提示先 `start` 或传 `--base-url`。

IPv6 地址使用 `[host]:port` 形式。

`daemon.lock` 检查：`FileLock::try_acquire` 返回 `None` 表示被占用；返回 `Some` 表示空闲，立即 `drop` 并视为陈旧；`LockError::Io` → `Unavailable`（3）。

### 5.4 `src/cli/output.rs`

```rust
pub enum Format { Table, Json, Yaml }

pub fn render_value(value: &Value, format: Format) -> Result<String, CliError>;
pub fn print_value(value: &Value, format: Format) -> Result<(), CliError>;
pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String;
pub fn print_table(headers: &[&str], rows: &[Vec<String>]);
pub fn fmt_time(ms: i64) -> String;
pub fn fmt_duration(ms: i64) -> String;
```

- 表格使用两空格分隔，左对齐；按东亚宽字符双宽计算列宽；不换行、不截断。
- 空值输出 `-`；布尔输出 `是 / 否`。
- 时间：毫秒时间戳转本地 `YYYY-MM-DD HH:MM:SS`；`<=0` 输出 `-`。
- 耗时：`<1000ms` 输出 `Nms`；`<60s` 输出 `X.Ys`；`<60m` 输出 `XmYs`；否则 `XhYm`；负数输出 `-`。
- JSON 使用 `serde_json::to_string_pretty`；YAML 使用 `serde_yaml::to_string`。
- 实体列表 JSON/YAML 通用结构为 `{ "kind": "...", "total": N, "items": [...] }`，每项含 `index`；`runs list` 额外包含 `page`、`pageSize`。

### 5.5 `src/cli/snapshot.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Client, Op, Workflow, Job, Runs }

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub schema_version: u32,
    pub kind: String,
    pub base_url: String,
    pub created_at_ms: i64,
    pub filters: Value,
    pub total: i64,
    pub items: Vec<SnapshotItem>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotItem {
    pub index: u32,
    pub id: String,
    pub name: String,
    pub summary: Value,
}

pub fn acquire(run_dir: &Path, kind: Kind) -> CliResult<FileLock>;
pub fn with_lock<T>(run_dir: &Path, kind: Kind, f: impl FnOnce() -> CliResult<T>) -> CliResult<T>;
pub fn save(run_dir: &Path, kind: Kind, base_url: &str, filters: Value,
            items: &[Value], id_key: &str, name_key: &str) -> CliResult<Snapshot>;
pub fn load(run_dir: &Path, kind: Kind, base_url: &str) -> CliResult<Snapshot>;
pub fn resolve_index(run_dir: &Path, kind: Kind, base_url: &str, index: u64)
    -> CliResult<SnapshotItem>;
```

- `schema_version = 1`；读到其他版本按损坏处理，提示重新 `list`。
- `acquire` 创建 `<runDir>/.cli-temp`，获取 `<kind>-list.lock`，最多等 5 秒；`LockError::Timeout → 8`，`LockError::Io → 1`。
- `save` 由调用方在锁内调用，写 `<kind>-list.json`，`write_atomic` 先写临时文件、`sync_all` 后原子替换。
- `load` 文件缺失 → 2；JSON 解析失败、版本不符、`kind` 不符、`total != items.len()`、`index` 不连续 → 1。
- `resolve_index` 在资源锁内读取快照，取到条目后释放锁；校验 `base_url`，不一致 → 8；序号不存在 → 7。
- 快照目录权限沿用运行目录；文件不包含密钥，只含名称、ID、列表摘要。
- `with_lock` 供需要“拉取 → 筛选 → 写快照 → 输出”整体持锁的调用方使用；当前命令在函数内显式持有 `acquire` 返回的 guard，效果相同。

各类 `summary` 字段（按列表 JSON 原始字段裁剪）：

| kind | summary |
| --- | --- |
| `client` | `type`、`description` |
| `op` | `version`、`type`、`description` |
| `workflow` | `version`、`nodeCount`、`needsUpdate`、`description` |
| `job` | `version`、`kind`、`enabled`、`targetKind`、`targetName`、`needsUpdate`、`description` |
| `runs` | `targetKind`、`targetName`、`status`、`triggeredBy`、`startedAtMs`、`durationMs`、`jobKind` |

`Job` 的 `targetKind` 从 `target.kind` 补取；`Runs` 的 `targetKind/targetName` 从 `target.kind`、`target.name` 补取；顶层字段存在时优先。

### 5.6 `src/cli/resolve.rs`

```rust
pub async fn list_items(api: &ApiClient, path: &str) -> CliResult<Vec<Value>>;

pub async fn resolve_entity(
    api: &ApiClient, run_dir: &Path, kind: Kind, list_path: &str,
    id_key: &str, name_key: &str, arg: &str,
) -> CliResult<String>;

pub async fn resolve_run(api: &ApiClient, run_dir: &Path, arg: &str)
    -> CliResult<String>;
```

`resolve_entity`：

1. `is_index`：`snapshot::resolve_index(run_dir, kind, api.base(), n)`，返回 `item.id`。
2. 其他（含 32 位十六进制）：`GET` 对应列表接口，按 `name` 精确匹配；唯一命中返回 ID；多条命中 → 8。
3. 名称未命中再按 ID 精确匹配；列表中没有但形如 32 位十六进制时直接作为 ID 返回，由后续详情/动作接口负责 404 → 7；仍无命中 → 7。

`resolve_run`：

1. `is_index`：读 `runs` 快照，返回 `item.id`。
2. 32 位十六进制：直接作为 Run ID 返回。
3. 其他：不按名称反查，直接返回用法错误（退出码 2），提示使用 32 位 ID 或 `runs list` 序号；Run 名称可能重复，且 `runs` 的引用口径只有 runId/序号。

`runs get --node <stepId>` 不单独提供解析函数：命令先 `GET /api/runs/{id}`，在 `run["steps"]` 中校验 `stepId` 存在，再请求该 Node 的记录；不存在 → 7。

### 5.7 `src/cli/commands/entity.rs`

使用 `EntityDef` 描述四类实体的差异：

```rust
pub struct EntityDef {
    pub kind: Kind,
    pub label: &'static str,
    pub list_path: &'static str,
    pub id_key: &'static str,
    pub name_key: &'static str,
}
```

函数：

- `list_entity(def, global, args)`：
  1. `snapshot::acquire(kind)` 持有资源锁。
  2. `GET list`；按 `--keyword` 对名称+描述做不区分大小写包含筛选。
  3. `snapshot::save` 保存筛选后的完整结果；默认输出全部匹配项。
  4. 仅在显式传 `--page` 或 `--page-size` 时分页；表格和 JSON 的 `index` 始终对应筛选结果内的序号。
  5. 输出完成后释放锁。
- `get_entity(def, global, args)`：
  1. `resolve_entity`。
  2. `GET detail_path(id)`。
  3. 输出完整 JSON/YAML。
- `import_entity(def, global, path)`：校验完整路径、读取文件、构造 `{yaml}` 或 `{zip}`、POST、输出结果 JSON。
- `export_entity(def, global, args)`：
  1. 校验 `output` 绝对路径；存在且非 `--force` → 8。
  2. `resolve_entity`。
  3. POST export；取 `yaml` 或 Base64 `zip`。
  4. `fsutil::write_atomic`；输出 `{ "filePath": "..." }`。

OP/Workflow 执行：

- `op run`：
  1. `resolve_entity(Client, client_ref)` 与 `resolve_entity(Op, op_ref)`。
  2. 解析 `--inputs` / `--inputs-file`，必须是 JSON 对象。
  3. POST `/api/ops/{id}/execute`，body `{clientId, inputs, workspace?}`。
  4. 输出 `{runId}`；`--wait` 时轮询。
- `workflow run`：同上，不需要 `clientId`；显式传 `--client` 退出 2。
- `job run`：只接受 `--wait`；显式传 `--client / --inputs / --inputs-file / --workspace` 退出 2；POST `/api/jobs/{id}/run`，body 空对象。

Job 启停：

- POST `/api/jobs/{id}/enable` / `disable`，输出完整 Job JSON。

`--wait`：

```rust
pub async fn wait_run(client: &ApiClient, run_id: &str) -> CliResult<()>;
```

- 每 500ms `GET /api/runs/{id}/status`；最多 30 分钟。
- 终态 `success` → 输出 `GET /api/runs/{id}`，返回 0。
- `failed / timeout / cancelled` → 先 stdout 输出详情，再返回 `WaitFailed`（4）。
- 30 分钟仍未终态 → `WaitFailed("等待超时")`。
- 404 → 7。

### 5.8 `src/cli/commands/runs.rs`

`RunsListArgs`（clap `Args`）字段：

| 参数 | JSON key | 取值 |
| --- | --- | --- |
| `--status` | `status` | `waiting / running / terminating / success / failed / cancelled / timeout` |
| `--triggered-by` | `triggeredBy` | `manual / schedule / single_op / single_workflow / retry` |
| `--target-kind` | `targetKind` | `op / workflow` |
| `--job-kind` | `jobKind` | `persistent / virtual` |
| `--time-range` | `timeRange` | `last_1h / last_24h / last_2d / last_3d / last_5d / last_30d` |
| `--workspace` | `workspace` | 字符串精确匹配 |
| `--version` | `version` | 数字字符串，匹配 `jobVersion` |
| `--keyword` | `keyword` | 名称 + 目标名称，不区分大小写包含 |

`--status / --triggered-by / --target-kind / --job-kind / --time-range` 由 clap `PossibleValuesParser` 校验，非法值退出码 2，不发请求。

`runs list`：

1. `snapshot::acquire(&dir, Kind::Runs)?` 持有资源锁；锁内 `GET /api/runs`、筛选、排序、写快照、分页并生成输出字符串，释放锁后再打印。
2. 分页：`--page` 默认 1，必须 `>=1`；`--page-size` 默认 20，范围 `1..=1000`；`--all` 忽略分页；非法值 clap 退出 2。
3. 表格列：`# / runId / 名称 / 目标类型 / 状态 / 触发方式 / 开始时间 / 耗时`。
4. 排序：先沿用 `GET /api/runs` 的 `COALESCE(started_at_ms, created_at_ms) DESC`，CLI 再按开始时间（缺失时用创建时间）稳定倒序，保证接口顺序变化时仍满足“最新在前”。
5. JSON/YAML 输出 `{kind:"runs", total, page, pageSize, items}`；每项含 `index`。

筛选实现与后端 `runs_export` 一致：

- `status`、`targetKind`、`jobKind`、`triggeredBy`、`workspace` 精确比较。
- `version`：`jobVersion` 为 null 的 virtual Run 不匹配任何版本。
- `timeRange`：`startedAtMs` 为空/0 不匹配；按当前时间减区间。
- `keyword`：`name` 与 `target.name` 拼接后小写包含。
`runs get`：

1. `resolve_run`。
2. `GET /api/runs/{id}`。
3. 没有 `--node`：输出完整 Run JSON/YAML。
4. 有 `--node`：`find_step`，再 `GET /api/runs/{id}/steps/{stepId}`；输出 `{runId, step, records}`。

`runs rerun`：

1. `resolve_run`。
2. POST `/api/runs/{id}/rerun`，body `{}`。
3. 输出 `{runId}`；`--wait` 轮询新 Run。

`runs terminate`：

1. `resolve_run`。
2. `--force`：直接 POST `{force:true}`，不确认。
3. 否则若 `--yes`：POST `{force:false}`。
4. 否则要求 `stdin.is_terminal()`；打印 runId、名称、状态，读取一行，必须等于 `YES`；非终端 → `Usage`。
5. 输出后端结果 JSON。

`runs export`：

1. 校验 `--output` 绝对路径且扩展名 `.xlsx`。
2. 目标存在且非 `--force` → `Conflict`。
3. 拆目录和文件名；构造 `{filters, filePath, fileName}`。
4. POST `/api/runs/export`；输出后端 `{filePath,count,detailCount}`。
5. 若 base URL 非本机回环地址，额外打印“文件写在后端机器”提示。

### 5.9 `src/lock.rs`

```rust
pub struct FileLock { file: std::fs::File, _path: std::path::PathBuf }

pub enum LockError { Timeout, Io(String) }

impl FileLock {
    pub fn acquire(path: &Path, timeout: Duration) -> Result<Self, LockError>;
    pub fn try_acquire(path: &Path) -> Result<Option<Self>, LockError>;
}
```

- 打开/创建锁文件，读写权限。
- Windows：`LockFileEx`，`LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY`，锁整个文件；失败且 `ERROR_LOCK_VIOLATION` 时重试。
- Unix：`flock(fd, LOCK_EX | LOCK_NB)`；`EWOULDBLOCK` 时重试。
- 重试间隔 100ms；`timeout=0` 只尝试一次。
- `try_acquire` 只尝试一次：锁空闲返回 `Some(guard)`，被占用返回 `None`；调用方用 `None` 判定“锁被持有”，用 `Some` 判定“锁空闲”，拿到 guard 后立即 `drop` 释放临时检查锁。
- `Drop` 解锁并关闭；进程退出由 OS 释放。
- 锁文件常驻，不删除；删除锁文件会破坏锁语义。

### 5.10 `src/instance.rs`

```rust
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub started_at_ms: i64,
    pub version: String,
}

pub fn daemon_json_path(run_dir: &Path) -> PathBuf;
pub fn daemon_lock_path(run_dir: &Path) -> PathBuf;
pub fn read_daemon_info(run_dir: &Path) -> Result<Option<DaemonInfo>, String>;
pub fn write_daemon_info(run_dir: &Path, info: &DaemonInfo) -> std::io::Result<()>;
pub fn remove_daemon_info(run_dir: &Path);
pub fn live_instance(run_dir: &Path) -> Result<Option<DaemonInfo>, String>;
pub fn process_matches(pid: u32) -> bool;
pub fn acquire_daemon_lock(run_dir: &Path) -> Result<FileLock, LockError>;
```

`DaemonInfo::base_url()`：`host` 为 `0.0.0.0` / `::` / 空时替换为 `127.0.0.1`；IPv6 字面量自动加 `[]`。

进程映像校验：

- Windows：`OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW`；取 `file_stem`，忽略大小写比较 `ai-automation`。
- Unix：`/proc/<pid>/exe` 的 `read_link()`，取 `file_name` 比较 `ai-automation`。
- 读取失败返回 `false`；`daemon.json` 视为陈旧。
- `live_instance` 还要求 `daemon.lock` 已被占用；`try_acquire` 能拿到锁说明实例已退出，按陈旧处理。
- `read_daemon_info` 遇到损坏 JSON 返回 `Ok(None)`（按陈旧处理），文件缺失同样返回 `Ok(None)`。

`daemon.json` 写入使用 `fsutil::write_atomic`；正常退出删除。

### 5.11 `src/daemon.rs`

```rust
pub async fn run(global: GlobalArgs) -> CliResult<()>;
pub async fn run_service(global: GlobalArgs, stop: watch::Receiver<bool>) -> CliResult<()>;
```

启动顺序：

1. `create_dir_all(data/logs/workspaces)`。
2. 获取 `daemon.lock`（`try_acquire`，不等待）；`Timeout` → `StartFailed("已有实例")`，`Io` → `StartFailed("运行目录不可用")`。
3. 读取 `daemon.json`；PID 存活且映像为 `ai-automation` → `StartFailed`。
4. 初始化日志；`console_log=false` 时不挂 stderr。
5. 建库、执行 schema、存量迁移。
6. 加载设置；`executor::set_run_dir`；`scripts::ensure_scripts`。
7. 创建 `watch::channel(false)`；构造 `App`，加入 `shutdown` sender。
8. `engine::recover_stale_runs`；`executor::cleanup_stale_result_dirs`。
9. `engine::spawn_scheduler(app.clone(), rx.clone())`。
10. 绑定 `TcpListener`；失败 → `StartFailed`。
11. 写 `daemon.json`；写失败 → 关闭 listener、返回 `StartFailed`，不进入 serve。
12. `api::build_router(app.clone())`；`axum::serve(...).with_graceful_shutdown(...)`。
13. 收到 Ctrl+C / 服务停止后发送 shutdown，等待 HTTP 任务与在途 Run（各最多 30 秒），删除 `daemon.json`，释放锁。

在途 Run 等待：

- 每 200ms 读取 `app.live` 中的在途 Run 数量。
- 最多 30 秒；超时仍继续退出。
- `waiting` 不等待，留给下次启动恢复。

### 5.12 `src/service.rs`

Windows 安装：

`install-service` 与 `service` 的参数由 `main` 以 `ServiceInstallArgs / ServiceNameArgs / ServiceRunArgs` 传入，`service` 模块不直接解析 clap。

```rust
pub fn install(args: &ServiceInstallArgs) -> CliResult<()>;
pub fn uninstall(args: &ServiceNameArgs) -> CliResult<()>;
pub fn run_dispatcher_foreground(args: ServiceRunArgs) -> CliResult<()>;
```

```rust
let run_dir = args.run_dir.clone()
    .unwrap_or_else(|| "C:\\ProgramData\\ai-automation".to_string());
let manager = ServiceManager::local_computer(
    None::<&str>,
    ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
)?;
let launch = vec![
    OsString::from("service"),
    OsString::from("--name"), OsString::from(&args.name),
    OsString::from("-c"), OsString::from(&run_dir),
    OsString::from("--host"), OsString::from(args.host.as_deref().unwrap_or("127.0.0.1")),
    OsString::from("--port"), OsString::from(args.port.unwrap_or(7878).to_string()),
];
let info = ServiceInfo {
    name: OsString::from(&args.name),
    display_name: OsString::from("AI Automation"),
    service_type: ServiceType::OWN_PROCESS,
    start_type: ServiceStartType::AutoStart,
    error_control: ServiceErrorControl::Normal,
    executable_path: std::env::current_exe()?,
    launch_arguments: launch,
    dependencies: vec![],
    account_name: None,
    account_password: None,
};
let svc = manager.create_service(&info, ServiceAccess::CHANGE_CONFIG)?;
svc.set_description("AI Automation 工作流编排服务")?;
svc.update_failure_actions(ServiceFailureActions {
    reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
    reboot_msg: None,
    command: None,
    actions: Some(vec![
        ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(5) },
        ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(10) },
        ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(30) },
    ]),
})?;
```

- `create_service` 已存在 → SCM 返回 `ERROR_SERVICE_EXISTS`，映射 `ServiceError`（6）。
- `--name` 只允许字母、数字、下划线、连字符；非法名称直接返回 2，不调用 SCM。
- `install-service` 只注册，不启动；提示用 `sc start <name>`。
- 不给 `LocalSystem` 以外账户；不写密码。

卸载：

- 打开 `QUERY_STATUS | STOP | DELETE`。
- 若状态不是 `Stopped`，`stop()`；每 500ms 查询，最多 10 秒。
- `delete()`；每 500ms 尝试打开，最多 5 秒，确认消失。
- 不删除运行目录。

SCM 入口：

```rust
define_windows_service!(ffi_service_main, service_main);

pub fn run_dispatcher_foreground(args: ServiceRunArgs) -> CliResult<()> {
    SERVICE_ARGS.set(args.clone()).map_err(...)?;
    service_dispatcher::start(args.name.as_str(), ffi_service_main)?;
    Ok(())
}

fn service_main(_arguments: Vec<OsString>) {
    // 从 SERVICE_ARGS 取参数，注册 handler，创建 Tokio runtime 调 daemon::run_service
}
```

- handler 接受 `STOP | SHUTDOWN`，返回 `StopPending`，发送 shutdown。
- `service_main` 内调用 `daemon::run_service`，完成后报 `Stopped`；正常退出退出码 0，启动/运行失败退出码 1，便于 SCM 触发失败恢复。
- `service --name` 的 name 由 `main` 传入，默认 `ai-automation`；必须与 SCM 注册名一致。
- `start` 以 `console_log=true` 调用 `daemon::run`；`service_main` 以 `console_log=false` 调用，避免写 stderr。
- `service` 默认运行目录 `C:\ProgramData\ai-automation`；`install` 未传 `-c` 时同样使用该目录；`-c` 必须是绝对路径。
- stdout/stderr 丢弃；日志写 `<runDir>/logs/ai-automation.log`。
- 启动、停止、致命错误写 Windows Application 事件日志。

事件日志：

- `install-service` 尽力在 `HKLM\SYSTEM\CurrentControlSet\Services\EventLog\Application\ai-automation` 注册事件源，`EventMessageFile` 指向当前 exe，`TypesSupported=7`；注册失败不阻断服务安装，仅影响事件日志可读性。
- `RegisterEventSourceW(None, "ai-automation")`。
- `ReportEventW(EVENTLOG_INFORMATION_TYPE/WARNING/ERROR, 0, event_id, ...)`。
- 事件 ID：`1000` 启动、`1001` 停止、`1002` 致命错误。
- `DeregisterEventSource`；非 Windows 空实现。

### 5.13 `src/engine.rs`

`App` 增加：

```rust
pub shutdown: tokio::sync::watch::Sender<bool>,
```

`spawn_scheduler` 改为：

```rust
pub fn spawn_scheduler(app: Arc<App>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(async move {
        // ... 初始化 scheduler ...
        loop {
            // ... 原有注册/移除逻辑 ...
            tokio::select! {
                _ = sleep(Duration::from_secs(1)) => {}
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() { break; }
                }
            }
        }
    });
}
```

- 只增加退出分支，不改变调度逻辑。
- `App` 的 `shutdown` sender 在 `daemon` 中创建；测试构造 `App` 时使用 `watch::channel(false).0`。

### 5.14 `src/main.rs`

- 删除 `#[tokio::main]`，改为同步 `fn main()`。
- 删除 `StartArgs` / `run_daemon` / `build_db_pool` / `init_logging` 的本地实现，迁移到 `daemon.rs` / `fsutil.rs`。
- 保留 `mod` 声明，新增 `mod cli; mod daemon; mod fsutil; mod instance; mod lock; mod service;`。
- 保留 `dirs_home()` 薄包装，供既有 `src/tests/main.rs` 使用；实现委托 `fsutil::home_dir`。
- `main` 只负责解析、分派、错误输出和退出码。
- `src/tests/main.rs` 仍测试 `dirs_home` 与既有启动参数兼容性。

### 5.15 `skills/ai-automation-cli/SKILL.md`

项目内 Skill，面向需要操作 AI Automation 的 Agent 或开发者，只描述“怎么调用 CLI”，不承载业务逻辑。

目录与格式：

```text
skills/
└─ ai-automation-cli/
   └─ SKILL.md
```

- YAML frontmatter 包含 `name: ai-automation-cli` 和 `description`。
- 正文使用 UTF-8 无 BOM + LF。
- 不包含可执行脚本、二进制或数据库文件。

可执行文件解析顺序：

| 顺序 | 条件 | 使用值 |
| --- | --- | --- |
| 1 | PATH 中存在 `ai-automation.exe` | `Get-Command ai-automation.exe -CommandType Application | Select-Object -First 1` 的 `Source` |
| 2 | PATH 中不存在 | `C:\develop\ai-automation\ai-automation.exe`（`.build\release.ps1` 的 `$DstExe`） |
| 3 | 两者都不存在 | 输出明确错误并停止；不回退 debug 产物或其他路径 |

- 第 2 项的绝对路径是 release 脚本的 `$DstExe` 部署路径；`D:\cargo_target\release\ai-automation.exe` 构建产物不作为 Skill 回退路径。

PowerShell 片段固定为：

```powershell
$cmd = Get-Command ai-automation.exe -CommandType Application -ErrorAction SilentlyContinue |
    Select-Object -First 1
$exe = if ($cmd) { $cmd.Source } else { 'C:\develop\ai-automation\ai-automation.exe' }
if (-not (Test-Path -LiteralPath $exe)) {
    throw "未找到 ai-automation.exe：PATH 与 $exe 均不可用，请先执行 .build\release.ps1"
}
& $exe version
```

内容结构：

1. 何时使用：查询/执行 Client、OP、Workflow、Job，查看/控制 Run，导入导出，Windows 服务。
2. 连接：`-c` 运行目录、`--base-url` 优先级、`daemon.json` 自动发现、`status/version` 的 7878 兜底。
3. 命令树：覆盖 `proposal.md` 6.1 的全部命令；实体 `list` 额外标注可选 `--page / --page-size`（默认输出全部），`runs list` 标注分页与 `--all`。
4. 序号与快照：先 `list` 后序号；快照路径、筛选结果、分页不变、`baseUrl` 校验、锁冲突退出码 8。
5. 输出：列表表格、详情 JSON、`--format json|yaml`；实体列表默认全部，显式分页参数才截取当前页。
6. 执行：`op run / workflow run / job run / runs rerun` 默认返回 `runId`；`--wait` 等待终态，非成功退出码 4。
7. 导入导出：完整路径、父目录自动创建、已存在拒绝、`--force` 覆盖。
8. 运行控制：`runs get --node`、普通终止输入 `YES`、`--yes`、`--force`。
9. Windows 服务：仅 Windows；`install-service / uninstall-service / service` 的 `--name` 与默认运行目录。
10. 退出码与错误格式。

约束：

- Skill 不直接调用 HTTP API，不直接读写 SQLite，不复制 CLI 参数校验。
- Skill 不自动安装、不自动构建、不自动修改 PATH。
- 示例必须能由 `ai-automation.exe --help` 和本设计第 7.1 节核对。
- 调用前先执行 `version`；PATH 版本与预期不符时提示，由调用方确认是否改用绝对路径。

## 6. 关键流程与时序

### 6.1 `start` 启动

```text
CLI start
  → daemon::run
  → create runDir/{data,logs,workspaces}
  → init logging
  → FileLock::acquire(daemon.lock, 0)
      ├─ 失败 → exit 5
      └─ 成功
  → read daemon.json
      ├─ PID 存活 + 映像为 ai-automation → exit 5
      └─ 陈旧 → 继续
  → build DB pool + schema + migrations
  → Settings::load + executor::set_run_dir + ensure_scripts
  → App { shutdown }
  → recover_stale_runs + cleanup_stale_result_dirs
  → spawn_scheduler(app.clone(), rx.clone())
  → TcpListener::bind
      ├─ 失败 → exit 5
      └─ 成功
  → write daemon.json
      ├─ 失败 → 关闭 listener、删除残留、exit 5
      └─ 成功
  → axum::serve(...).with_graceful_shutdown(rx.changed())
  → on shutdown: send true → wait active runs ≤30s → remove daemon.json → drop lock
```

### 6.2 列表与快照写入

```text
CLI <kind> list
  → resolve base URL
  → snapshot::acquire(kind)  // 持锁到输出结束
  → GET list API
  → filter(keyword/status/...)
  → assign index 1..N
  → build Snapshot（含 summary）
  → fsutil::write_atomic(kind-list.json)
  → paginate（仅显式分页参数）
  → render table/json/yaml
  → drop lock
```

失败处理：

- GET 失败：不写快照，返回 HTTP 错误；旧快照保留。
- 写快照失败：返回 `Io`，不打印列表。
- 渲染失败：返回 `Io`；快照已写入，下一次可用。

### 6.3 序号解析

```text
CLI <kind> get 3
  → is_index("3") = true
  → snapshot::resolve_index(kind, 3, baseUrl)
      → read <kind>-list.json
      → schema/kind/index 校验
      → baseUrl 校验
      → items[2]
  → GET /api/<kind>/{id}
```

- 快照缺失：`错误 [SNAPSHOT_MISSING]: 未找到 <kind> 列表快照，请先执行 ... list`。
- 快照损坏：`错误 [SNAPSHOT_CORRUPT]: 快照损坏，请重新执行 ... list`。
- 锁超时：`错误 [CONFLICT]: 等待 <kind> 列表锁超时（5 秒）`。
- `baseUrl` 不一致：`错误 [BASE_URL_MISMATCH]: 快照属于 <A>，当前连接为 <B>；请重新执行 list`。

### 6.4 OP 执行

```text
CLI op run deploy --client 2 --inputs '{"x":1}' --wait
  → resolve OP "deploy"（名称/ID/序号）
  → resolve Client "2"（client-list.json 序号）
  → parse inputs
  → POST /api/ops/{opId}/execute
  → { runId }
  → --wait: poll /api/runs/{runId}/status
      → success: GET /api/runs/{runId}, exit 0
      → failed/timeout/cancelled: 输出详情, exit 4
```

### 6.5 Runs 详情与 Node

```text
CLI runs get 5 --node node-3
  → resolve runId from runs-list.json[4]
  → GET /api/runs/{runId}
  → find stepId == "node-3"
  → GET /api/runs/{runId}/steps/node-3
  → output {runId, step, records}
```

### 6.6 终止确认

```text
CLI runs terminate 2
  → resolve runId
  → stdin.is_terminal?
      ├─ 否 → exit 2，提示 --yes
      └─ 是 → 打印 runId/名称/状态，读一行
              ├─ != YES → exit 2，不请求
              └─ == YES → POST {force:false}
CLI runs terminate 2 --force
  → POST {force:true}，不确认
```

### 6.7 Windows 服务

```text
install-service
  → 非 Windows → exit 6
  → ServiceManager::local_computer(CONNECT|CREATE_SERVICE)
  → create_service(ServiceInfo)
  → set_description + update_failure_actions
  → 输出服务名与启动提示

service
  → service_dispatcher::start
  → SCM 调用 service_main
  → register handler(STOP|SHUTDOWN)
  → daemon::run(console_log=false)
  → Stop → StopPending → shutdown → Stopped
```

### 6.8 优雅退出

```text
Ctrl+C / SIGTERM / SCM Stop
  → shutdown.send(true)
  → scheduler select 退出
  → axum graceful shutdown 停止接收新请求
  → wait_active_runs(30s)
  → remove daemon.json
  → drop daemon.lock
```

## 7. 接口与数据契约

### 7.1 CLI 命令与参数

| 命令 | 参数 | 输出 |
| --- | --- | --- |
| `start` | 全局 `-c/--host/--port/--static` | 日志；无 JSON |
| `status` | 全局连接参数 | 后端 status JSON |
| `version` | 全局连接参数 | 后端 version JSON |
| `client list` | `--keyword`、`--page`、`--page-size`、`--format table|json|yaml` | 表格/列表 JSON；默认全部 |
| `client get <ref>` | `--format json|yaml` | 完整 Client |
| `client import <file>` | 无 | 后端返回的 Client |
| `client export <ref> --output <path>` | `--force` | `{filePath}` |
| `op list` | 同 Client | 表格/列表 JSON |
| `op get <ref>` | 同 Client | 完整 OP |
| `op run <ref> --client <ref>` | `--inputs`/`--inputs-file`、`--workspace`、`--wait` | `{runId}` 或 Run |
| `op import <file>` | 无 | 后端返回的 OP |
| `op export <ref> --output <path>` | `--force` | `{filePath}` |
| `workflow list/get/import/export` | 同 OP | 同上 |
| `workflow run <ref>` | `--inputs`/`--inputs-file`、`--workspace`、`--wait` | `{runId}` 或 Run |
| `job list/get/import/export` | 同 OP | 同上 |
| `job run <ref>` | `--wait` | `{runId}` 或 Run |
| `job enable/disable <ref>` | 无 | 更新后的 Job |
| `runs list` | 筛选参数、`--page`、`--page-size`、`--all`、`--format` | 表格/列表 JSON |
| `runs get <ref>` | `--node <stepId>`、`--format` | 完整 Run / Node 记录 |
| `runs rerun <ref>` | `--wait` | `{runId}` 或 Run |
| `runs terminate <ref>` | `--force`、`--yes` | 后端结果 |
| `runs export --output <path>` | 筛选参数、`--force` | `{filePath,count,detailCount}` |
| `install-service` | `[-c]`、`--name`、`--host`、`--port` | 文本；`-c` 默认 `C:\ProgramData\ai-automation` |
| `uninstall-service` | `--name` | 文本 |
| `service` | `-c`、`--name`、`--host`、`--port` | 无（SCM） |

`<ref>` = `<名称|ID|序号>`；`runs` 的 `<ref>` = `<runId|序号>`。

### 7.2 HTTP 映射

| CLI | 方法 | 路径 | 请求体 |
| --- | --- | --- | --- |
| `client list` | GET | `/api/clients` | - |
| `client get` | GET | `/api/clients/{id}` | - |
| `client import` | POST | `/api/clients/import` | `{yaml}` |
| `client export` | POST | `/api/clients/{id}/export` | `{}` |
| `op list/get` | GET | `/api/ops`、`/api/ops/{id}` | - |
| `op run` | POST | `/api/ops/{id}/execute` | `{clientId,inputs,workspace?}` |
| `op import/export` | POST | `/api/ops/import`、`/api/ops/{id}/export` | `{yaml}` / `{}` |
| `workflow list/get` | GET | `/api/workflows`、`/api/workflows/{id}` | - |
| `workflow run` | POST | `/api/workflows/{id}/execute` | `{inputs,workspace?}` |
| `workflow import/export` | POST | `/api/workflows/import`、`/api/workflows/{id}/export` | `{zip}` / `{}` |
| `job list/get` | GET | `/api/jobs`、`/api/jobs/{id}` | - |
| `job run` | POST | `/api/jobs/{id}/run` | `{}` |
| `job enable/disable` | POST | `/api/jobs/{id}/enable`、`/api/jobs/{id}/disable` | `{}` |
| `job import/export` | POST | `/api/jobs/import`、`/api/jobs/{id}/export` | `{zip}` / `{}` |
| `runs list` | GET | `/api/runs` | - |
| `runs get` | GET | `/api/runs/{id}` | - |
| `runs get --node` | GET | `/api/runs/{id}` + `/api/runs/{id}/steps/{stepId}` | - |
| `runs status` | GET | `/api/runs/{id}/status` | - |
| `runs rerun` | POST | `/api/runs/{id}/rerun` | `{}` |
| `runs terminate` | POST | `/api/runs/{id}/terminate` | `{"force":bool}` |
| `runs export` | POST | `/api/runs/export` | `{filters,filePath,fileName}` |
| `status/version` | GET | `/api/system/status`、`/api/system/version` | - |

### 7.3 快照结构

```json
{
  "schemaVersion": 1,
  "kind": "runs",
  "baseUrl": "http://127.0.0.1:7878",
  "createdAtMs": 1796745235000,
  "filters": { "status": "failed" },
  "total": 2,
  "items": [
    {
      "index": 1,
      "id": "a1b2c3d4e5f60718293a4b5c6d7e8f90",
      "name": "deploy",
      "summary": {
        "targetKind": "workflow",
        "targetName": "deploy",
        "status": "failed",
        "triggeredBy": "manual",
        "startedAtMs": "1796745000000",
        "durationMs": "12000",
        "jobKind": "virtual"
      }
    }
  ]
}
```

- `total == items.len()`。
- `index` 连续，从 1 开始。
- `summary` 字段值可能是字符串或数字，按后端原值保存；读取方只用于展示。
- `filters` 保存本次 `list` 的筛选条件；消费方不重新解释。
- `baseUrl` 为规范化后的 `http://host:port`。

### 7.4 `daemon.json`

```json
{
  "pid": 12345,
  "host": "127.0.0.1",
  "port": 7878,
  "startedAtMs": 1796745235000,
  "version": "0.1.0"
}
```

- `host` 为可连接地址；监听 `0.0.0.0` / `::` 时写 `127.0.0.1`。
- 写入使用原子替换；退出时删除。
- 读取方必须校验 PID 存活且映像为 `ai-automation`。

### 7.5 错误与退出码

```text
错误 [CODE]: message
```

| 退出码 | 含义 | 典型场景 |
| --- | --- | --- |
| 0 | 成功 | 命令完成 |
| 1 | 通用失败 | IO、JSON/YAML 解析、5xx、快照损坏 |
| 2 | 用法/缺少快照 | 参数冲突、缺少 `--client`、无快照、非终端确认、服务名非法、导入/导出路径非绝对路径 |
| 3 | 未发现 daemon | 无 `daemon.json`、PID 映像不符、连接失败 |
| 4 | `--wait` 失败 | failed/timeout/cancelled、等待超时 |
| 5 | 启动失败 | 已有实例、端口占用、运行目录不可用 |
| 6 | 服务失败 | 非 Windows、非管理员、SCM 错误 |
| 7 | 目标不存在 | 实体/Run/Node 不存在、序号越界 |
| 8 | 校验/冲突 | 400/409/422、快照锁占用、baseUrl 不匹配、导出文件已存在 |

### 7.6 `runs export` 请求

```json
{
  "filters": {
    "status": "failed",
    "targetKind": "workflow",
    "keyword": "deploy"
  },
  "filePath": "C:\\exports",
  "fileName": "runs-20261209.xlsx"
}
```

- `filePath` 是目录；`fileName` 是文件名。
- CLI 从 `--output` 拆分；父目录不存在时由后端 `write_out_file` 创建。
- 后端返回 `{filePath,count,detailCount}`。

### 7.7 Skill 可执行文件契约

| 优先级 | 输入 | 结果 |
| --- | --- | --- |
| 1 | PATH 中存在 `ai-automation.exe`（Application） | 调用该路径 |
| 2 | PATH 不存在，`C:\develop\ai-automation\ai-automation.exe` 存在 | 调用该绝对路径 |
| 3 | 两者都不存在 | 报错并停止，不执行任何 CLI 请求 |

- Skill 只负责选择路径；版本、命令、参数、退出码仍由 CLI 自身决定。
- 第 2 行绝对路径是 release 脚本的 `$DstExe`；不使用 `D:\cargo_target\release` 构建产物作为回退。
- Skill 的示例统一使用 `& $exe <args>`，避免 PowerShell 把路径当字符串执行。
- Skill 不设置 `AI_AUTOMATION_*` 环境变量，不修改 `PATH`。

## 8. 数据模型与存储

### 8.1 快照文件

- 位置：`<runDir>/.cli-temp/`，与运行目录同生命周期。
- 文件名固定五类；切换 `-c` 即切换快照集，互不覆盖。
- 单条摘要约 200-500 字节；1 万条 Run 约 2-5 MB，可接受。
- 快照不存 `steps`、`inputs`、`outputs`、`rawOutput`，避免 Run 详情膨胀。
- 快照损坏时不做自动修复，提示重新 `list`。

### 8.2 锁文件

- `<kind>-list.lock` 常驻，内容为空。
- 锁是 OS 级 advisory lock；不依赖文件存在性。
- 同一资源 `list` 与序号解析互斥；不同资源使用不同锁文件，可并行。
- `daemon.lock` 复用同一 `FileLock`，`timeout=0`。
- 不删除锁文件；删除会破坏“同一 inode”语义。

### 8.3 数据库

- 不新增表、字段、索引、迁移。
- CLI 不直接查询数据库；所有数据来自 HTTP。
- daemon 启动迁移逻辑从 `main.rs` 原样迁移到 `daemon.rs`，不改变 SQL。

## 9. 技术选型与理由

| 决策 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| CLI 框架 | `clap` derive | 项目已用；类型安全；自动 help/version | 手写解析 |
| HTTP | `reqwest` | 项目已用；支持 JSON | 手写 TCP |
| 快照格式 | JSON | 已有 `serde_json`；可读可调试 | YAML、SQLite |
| 文件锁 | OS `LockFileEx` / `flock` | 进程崩溃自动释放；无 PID 死锁 | 锁文件存在性 + PID |
| 原子写 | 临时文件 + `rename` / `MoveFileExW` | 避免半写文件 | 直接 `fs::write` |
| 服务 | `windows-service` | 已有依赖；封装 SCM | 手拼 `sc.exe` |
| 事件日志 | `windows-sys` | 已有依赖；无需新 crate | 只写文件 |
| 退出信号 | `tokio::sync::watch` | 单值广播；适合一次退出 | `broadcast`、`Notify` |
| 表格 | 手写简单表格 | 不引入新依赖；满足精简输出 | `tabled`、`comfy-table` |

## 10. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| 后端未启动 | `DAEMON_NOT_FOUND`，退出码 3；`status/version` 兜底 7878 |
| `daemon.json` 损坏 | 视为未发现；非 `status/version` 退出码 3 |
| 快照缺失 | 退出码 2，提示先 `list` |
| 快照损坏 | 退出码 1，提示重新 `list` |
| 快照 `baseUrl` 不一致 | 退出码 8，提示重新 `list` |
| 快照锁 5 秒未获取 | 退出码 8，提示稍后重试 |
| `list` 请求失败 | 不写快照；返回 HTTP 映射错误 |
| `list` 写盘失败 | 退出码 1；不打印列表 |
| 序号越界 | 退出码 7，输出快照总数 |
| 名称/ID 未命中 | 退出码 7 |
| 后端 400/409 | 退出码 8，保留后端 `code` 与 `message` |
| 后端 404 | 退出码 7 |
| 后端 5xx | 退出码 1 |
| `--wait` 30 分钟未终态 | 退出码 4，提示可稍后 `runs get` |
| 导出目标已存在 | 未传 `--force` 退出码 8 |
| 导出响应缺字段 | 退出码 1 |
| 服务非 Windows | 退出码 6 |
| 服务非管理员 | SCM 拒绝，退出码 6 |
| 服务已存在 | 退出码 6，提示先卸载 |
| 服务停止 10 秒未完成 | 退出码 6，保留注册 |
| 优雅退出 30 秒未收敛 | 记 WARN 后退出；下次启动恢复 |
| Skill 找不到 `ai-automation.exe` | PATH 与 release 绝对路径都不存在 | 明确报错并停止；不回退 debug 或其他目录 |

## 11. 性能与容量

- `list` 一次拉全量，内存与后端返回量成正比；`runs` 默认只展示 20 条，但快照仍保存全量筛选结果。
- 1 万条 Run 快照约 2-5 MB；10 万条约 20-50 MB，属于可接受上限；超过时建议先筛选。
- 快照写入是 O(N) 序列化；1 万条约几十毫秒。
- `list` 持锁期间包含 HTTP 请求；锁等待上限 5 秒，慢请求会让并发同资源命令失败，这是“不能并行”的显式代价。
- 序号解析只读本地 JSON，O(1) 定位。
- `--wait` 轮询间隔 500ms；30 分钟最多 3600 次状态请求。
- 表格渲染 O(N)，不额外请求。
- 服务启动与 daemon 相同；不引入额外线程池。

## 12. 安全与权限

- CLI 日志只输出错误与提示，不输出 Client 环境变量值、Token、密码。
- `client get` / `op get` 等详情按用户请求输出完整字段；这是显式查询，不属于日志泄露。
- 快照只含 ID、名称、列表摘要，不含密钥和输出正文。
- 导入文件路径由用户提供；CLI 只读本地文件，不执行文件内容。
- `--output` 必须绝对路径；父目录自动创建；已存在默认拒绝，降低误覆盖。
- Windows 服务以 `LocalSystem` 运行；安装/卸载需要管理员权限。
- 不新增远程监听；daemon 仍按 `--host/--port` 绑定。
- `--base-url` 可连接远程实例；`runs export` 的文件落在后端机器，CLI 明确提示。

## 13. 兼容性与迁移

- 移除 `start` 的 `run` 别名；旧脚本 `ai-automation run` 不再启动 daemon，CLI 识别该词后返回退出码 2，并提示改用 `start` 或 `job run`。该迁移入口为 clap 隐藏命令，不出现在 `--help` 命令树中。
- `status / version` 的命令名、输出结构、`--base-url` 行为保持；`--base-url` 变成全局参数后仍可放在子命令后。
- 无参数执行仍等价于 `start`。
- 不改变 API；旧版后端可被新版 CLI 使用（除 `daemon.json` 不存在时需显式 `--base-url`）。
- 不改变数据库；旧运行目录可直接使用。
- 快照 `schemaVersion` 不匹配时按损坏处理，重新 `list` 即可，不需要迁移。
- Windows 服务名冲突时不覆盖；先卸载再安装。
- Skill 只引用本设计已存在的命令和参数；CLI 后续新增命令时需同步更新 Skill。

## 14. 可测性与可观测性

### 14.1 测试切入点

- `Cli::try_parse_from`：命令树、互斥参数、默认值、`--help`。
- `cli::http`：用 axum 在 `127.0.0.1:0` 起测试服务，验证 GET/POST、错误映射、超时。
- `cli::snapshot`：临时目录写读、筛选序号、分页不变、原子替换、损坏/缺失/版本不符。
- `lock`：两个线程/进程抢同一锁，验证 5 秒超时与释放后可获取；不同锁可并行。
- `resolve`：序号、32 位 ID、纯数字名称、越界、baseUrl 不匹配。
- `output`：表格列、时间/耗时格式化、JSON/YAML。
- `commands`：用测试 HTTP 服务验证各命令的请求体与输出。
- `daemon`：`fsutil::default_run_dir`、`daemon.json` 读写、PID 映像校验的纯函数分支。
- `service`：参数解析、非 Windows 错误；Windows 安装/卸载手工验收。
- `skills/ai-automation-cli`：PATH 命中、PATH 缺失走绝对路径、两者缺失报错、命令示例与 `--help` 一致。

### 14.2 日志与可观测性

- CLI 错误统一 stderr：`错误 [CODE]: message`。
- daemon 日志继续写 `<runDir>/logs/ai-automation.log`；服务模式不写 stderr。
- 服务启动/停止/致命错误写 Windows Application 事件日志。
- 快照锁超时、快照损坏、baseUrl 不匹配均有明确错误文案。
- 不新增指标、追踪；沿用现有 `TraceLayer`。

## 15. 风险与待确认项

| 风险 | 影响 | 应对 |
| --- | --- | --- |
| 快照与实时列表存在时间差 | 序号可能指向已删除/已变化对象 | 后端 404 映射 7；提示重新 `list` |
| 纯数字实体名称 | 与序号冲突 | 文档要求改用 ID |
| 同资源并发 `list` | 快照互相覆盖 | OS 文件锁串行；5 秒超时 |
| 锁被异常进程长期占用 | 列表/序号不可用 | OS 锁随进程退出释放；超时提示 |
| `list` 持锁期间网络慢 | 并发同资源命令失败 | 明确 5 秒上限；提示稍后重试 |
| `runs` 全量快照较大 | 磁盘/序列化开销 | 只存摘要；必要时先筛选 |
| 远程 `runs export` | 文件不在 CLI 本机 | 输出路径归属提示；后续需求再做下载 |
| Windows 服务需管理员 | 自动化测试无法覆盖真实安装 | 参数/错误路径自动化；本机手工验收 |
| Linux systemd 未实现 | Linux 无法用系统服务托管 | 本期仅 Windows；记为遗留事务 |
| 移除 `run` 别名 | 旧脚本失效 | 帮助与文档注明迁移 |

待确认项：无。设计口径已由用户确认，可进入任务规划。

## 16. 追溯关系

| 需求条目 | 设计章节 | 用例 | 测试 |
| --- | --- | --- | --- |
| 五组命令与命令树 | 5.1、7.1 | UC-CLI-01、UC-CLI-03 | CLI-01、CMD-01 |
| HTTP-only、不碰 DB | 4.1、5.3、8.3 | UC-CLI-03 | API-01、REG-01 |
| 名称/ID/序号定位 | 5.6、6.3 | UC-CLI-03、UC-CLI-04 | RES-01～RES-05 |
| 列表快照落盘 | 5.5、6.2、7.3 | UC-CLI-02 | SNAP-01～SNAP-07 |
| 资源锁与并发 | 5.9、6.2、8.2 | UC-CLI-14 | SNAP-07、LOCK-01～LOCK-03 |
| 列表输出与格式 | 5.4、6.2 | UC-CLI-02 | OUT-01～OUT-04 |
| OP/Workflow/Job 执行 | 5.7、6.4 | UC-CLI-06～UC-CLI-08 | RUN-01～RUN-05 |
| Runs 列表/详情/Node | 5.8、6.5 | UC-CLI-10 | RUN-06～RUN-10 |
| 重跑/终止/强制终止 | 5.8、6.6 | UC-CLI-11～UC-CLI-13 | RUN-11～RUN-15 |
| 导入导出 | 5.7、5.8 | UC-CLI-09 | IO-01～IO-06 |
| daemon.json 与单实例 | 5.10、5.11、6.1 | UC-CLI-01、UC-CLI-16 | DAEMON-01～DAEMON-05 |
| 优雅退出 | 5.11、5.13、6.8 | UC-CLI-16 | DAEMON-06～DAEMON-08 |
| Windows 服务 | 5.12、6.7 | UC-CLI-15 | SVC-01～SVC-06 |
| 错误码 | 5.2、7.5、10 | UC-CLI-17 | ERR-01～ERR-08 |
| 兼容性 | 13 | UC-CLI-18 | REG-01～REG-03 |
| CLI 使用 Skill | 5.15、7.7 | UC-CLI-19 | SKILL-01～SKILL-05 |

## 补充（2026-12-10）

### 1. 适用范围与替代关系

- 本节只调整 `src/cli/commands/runs.rs` 的 `runs get --node` 分支。
- 替代 `5.8` 中“有 `--node`：先查 Run，再 `GET /api/runs/{id}/steps/{stepId}`”的旧流程，以及 `6.5` 的旧时序。
- 复用 `src/cli/http.rs::ApiClient::get_query` 与现有实时结果接口，不修改后端 `src/api/run.rs`、数据库或前端页面。
- `RunsGetArgs` 不新增字段；仍只有 `id`、`--node`、`--format`。

### 2. 数据来源判定

```text
CLI runs get <runId|序号> --node <stepId>
  → resolve_run
  → GET /api/runs/{runId}                     # 仅校验 stepId 存在
  → GET /api/runs/{runId}/steps/{stepId}      # 先查 step 状态与记录
  → 取该 stepId 下 (activationSeq, retrySeq) 最大的记录
      ├─ status = waiting / running
      │    → GET /api/runs/{runId}/steps/{stepId}/output
      │       ?activationSeq=<a>&retrySeq=<r>
      │       &stdoutOffset=0&stderrOffset=0
      │       ├─ 200 → 持续读取 hasMore，组装统一 Step 结果
      │       ├─ 404 OUTPUT_NOT_FOUND → 再调 steps 记录接口，组装统一结果
      │       └─ 200 但 status 已终态 → 再调 steps 记录接口，组装统一结果
      └─ status = success / failed / timeout / cancelled
           → 直接用第 2 次请求的记录组装统一 Step 结果
```

判定使用 step 记录查询接口返回的最新记录；数据来源只影响内部取值，不进入输出结构。CLI 全程走 HTTP 接口，不直接访问 SQLite。

### 3. 实时读取

新增内部函数：

```rust
pub(crate) fn latest_step_record<'a>(run: &'a Value, step: &str) -> Option<&'a Value>;

async fn read_live_output(
    api: &ApiClient,
    run_id: &str,
    step_id: &str,
    activation: i64,
    retry: i64,
) -> CliResult<Value>;

async fn node_result(
    api: &ApiClient,
    run_id: &str,
    step_id: &str,
) -> CliResult<Value>;
```

`read_live_output` 规则：

1. 首轮传 `stdoutOffset=0`、`stderrOffset=0`，并显式传 `activationSeq/retrySeq`。
2. 每轮把 `stdout`、`stderr` 追加到累计字符串；`reset=true` 时先清空累计内容。
3. 用响应的 `stdoutOffset`、`stderrOffset` 作为下一轮 offset；缺失时保留上一轮值。
4. `hasMore=true` 时立即续读；最多 `1024` 轮。
5. 达到轮次上限时返回已读内容，并保留 `hasMore=true`。
6. 返回内部对象字段：`status`、`activationSeq`、`retrySeq`、`stdout`、`stderr`、`stdoutOffset`、`stderrOffset`、`hasMore`。
7. `get_query` 的 `OUTPUT_NOT_FOUND` 由 `node_result` 捕获并再调 step 记录查询接口；其他错误原样返回。

`node_result` 先调用 step 记录查询接口取状态，再按状态分流，并把两种来源归一：

- 实时分支：`status=response.status`，`result=累计 stdout`，`stderr=累计 stderr`，`hasMore=response.hasMore`，`records=[]`。
- 步骤记录接口分支：取记录列表第一条（接口已按 `activationSeq/retrySeq` 倒序），`status=record.status`，`activationSeq/retrySeq` 取该记录，`result=record.rawOutput`，`stderr=null`，`hasMore=false`，`records=完整列表`。

### 4. 输出结构

统一结构：

```json
{
  "runId": "...",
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
  "runId": "...",
  "step": "node-3",
  "status": "success",
  "activationSeq": 1,
  "retrySeq": 1,
  "result": "完整输出",
  "stderr": null,
  "hasMore": false,
  "records": [ ... ]
}
```

- `status` 来自当前 StepRecord；`waiting/running` 表示尚未结束，其余为终态。
- `result` 是统一结果字段：运行中取实时 stdout，已结束取最新记录 `rawOutput`。
- `stderr` 运行中取实时 stderr；数据库不单独保存 stderr，已结束时固定 `null`，错误信息仍在 `records[].error`。
- `records` 始终存在：运行中为空数组；已结束为完整记录列表。
- `hasMore` 只表示实时读取是否因轮次上限被截断；步骤记录接口分支固定 `false`。
- 不返回 `source`、`live`、`stdoutOffset/stderrOffset` 等读取实现字段。
- 不把实时 stdout/stderr 写进合成 record，避免与 `rawOutput`、`exitCode` 等数据库字段混淆；统一结果只在根字段呈现。

### 5. 错误与竞态

| 场景 | 处理 |
| --- | --- |
| Run 不存在 | `resolve_run` 或 `GET /api/runs/{id}` 返回 404，退出 7 |
| `stepId` 不在 `steps` | `CliError::not_found`，退出 7 |
| 实时接口 `OUTPUT_NOT_FOUND` | 再调 step 记录查询接口 |
| 实时接口 200 但 `status` 已终态 | 丢弃实时结果，再调 step 记录查询接口 |
| 实时接口 `STEP_NOT_FOUND` / `RUN_NOT_FOUND` | 保留后端 code，退出 7 |
| 实时接口 400 | 保留 `VALIDATION_ERROR`，退出 8 |
| 实时接口 500 | 保留 `INTERNAL_ERROR`，退出 1 |
| 再调 step 记录查询接口仍无记录 | 输出 `status=""`、`result=""`、空 `records`，保持既有空结果行为 |

竞态处理：

- 使用 step 记录查询接口返回的 `activationSeq/retrySeq` 固定记录，避免实时接口缺省取到另一条记录。
- 如果读取过程中步骤结束，下一轮返回 `OUTPUT_NOT_FOUND`，`node_result` 捕获后再调 step 记录查询接口，用户只看到最终结果。
- 如果实时接口首轮就返回 200 且 `status` 已终态，再调 step 记录查询接口，不输出可能不完整的片段。

### 6. 兼容性

- `runs get` 无 `--node` 完全不变。
- `runs get --node` 的步骤记录接口分支保留 `{runId, step, records}`，新增 `status`、`activationSeq`、`retrySeq`、`result`、`stderr`、`hasMore`，属于向后兼容加字段。
- 运行中分支由旧的 `records: []` 变为统一结果字段；`records` 仍为空数组。
- 输出不出现 `source` / `live`；调用方只按 `status` 和 `result` 读取。
- `--format json|yaml` 只影响序列化，不影响数据来源判定。

### 7. 测试点

- 单元：`latest_step_record` 在多个 `activationSeq/retrySeq` 中选最大；同 stepId 单条；无匹配。
- 集成：长任务运行中 `runs get --node` 返回 `status=waiting/running`，`result` 含首段输出，`records=[]`。
- 集成：任务完成后同一命令返回终态 `status`，`result` 与 `records[].rawOutput` 含完整输出。
- 集成：输出对象不含 `source` / `live` 字段。
- 集成：不存在的 `stepId` 仍退出 7。
- 回归：`runs get` 无 `--node` 输出不变；`cargo test` 全绿。
