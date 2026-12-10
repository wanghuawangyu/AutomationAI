# CLI 新增子命令 —— 任务清单

## 1. 里程碑

| 编号 | 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- | --- |
| M1 | CLI 基础设施 | 命令树可解析，`main` 同步入口可编译，错误码与输出层就绪 | `src/cli/{mod,error,http,output}.rs`；`main.rs` 分派骨架 | `cargo check` 通过；`--help` 可见全部命令；CLI 单测通过 |
| M2 | 快照与锁 | 列表快照、原子写、文件锁、名称/ID/序号解析可用 | `src/lock.rs`、`src/fsutil.rs`、`src/cli/{snapshot,resolve}.rs` | 快照/锁/解析单测通过；5 秒超时与原子替换用例通过 |
| M3 | 实体命令 | Client / OP / Workflow / Job 的查询、执行、导入导出可用 | `src/cli/commands/entity.rs` 及四组命令接线 | 四组命令对测试 HTTP 服务跑通；请求体与输出断言通过 |
| M4 | Runs 命令 | 运行历史查询、Node 详情、重跑、终止、导出可用 | `src/cli/commands/runs.rs` | Runs 全部用例通过；确认与强制终止行为正确 |
| M5 | daemon 管理 | `daemon.json` 发现、单实例、优雅退出可用 | `src/instance.rs`、`src/daemon.rs`；`engine.rs` / `main.rs` 改造 | 启动/状态/重复启动/Ctrl+C 用例通过 |
| M6 | Windows 服务 | 安装、卸载、SCM 停止、事件日志可用 | `src/service.rs` | 非 Windows 退出 6；管理员环境手工安装/卸载/停止通过 |
| M7 | 测试与验收 | 单元、集成、回归、手工验收、Skill 完成 | 测试代码、验收记录、`skills/ai-automation-cli/SKILL.md`、文档同步 | `cargo test` 全绿；UI 回归全绿；Skill 用例通过；验收记录完整 |

## 2. 任务清单

### 2.1 M1 CLI 基础设施

#### T1.1 命令树与 `main` 同步入口

| 项 | 内容 |
| --- | --- |
| 任务 | 用 clap derive 重建 `Cli`/`GlobalArgs`/`Command`：保留 `start/status/version`，新增 `install-service/uninstall-service/service` 与 `client/op/workflow/job/runs` 五组命令；移除 `start` 的 `run` 别名；`main` 先拆 `Cli { global, command }`，再分派 |
| 涉及文件 | `src/main.rs`、`src/cli/mod.rs` |
| 产出物 | 可解析的命令树；`GlobalArgs` 与 command 分离；`main` 的服务命令分支与 Tokio runtime 分支 |
| 设计条目 | 4.2、4.3、5.1、13.1 |
| 完成判据 | `cargo check`；`cargo run -- --help` 可见全部命令且不显示旧 `run`；`cargo run -- client --help` 可见 `list/get/import/export`；`cargo run -- run` 退出 2 并提示改用 `start` / `job run` |
| 回退 | 只回退 `src/cli/mod.rs` 与 `main.rs` 的命令枚举，不影响既有 daemon 代码 |

#### T1.2 错误类型与退出码

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `CliError { code, kind, message }`、构造器与 `render()`；统一 stderr 输出；HTTP 状态与业务错误映射 |
| 涉及文件 | `src/cli/error.rs`、`src/cli/http.rs`、`src/cli/mod.rs` |
| 产出物 | 0～8 退出码映射；`错误 [CODE]: message` 展示函数 |
| 设计条目 | 5.2、6.6、10.5 |
| 完成判据 | 单测覆盖 `USAGE/DAEMON_NOT_FOUND/RUN_FAILED/START_FAILED/SERVICE_ERROR/NOT_FOUND/VALIDATION_ERROR/SNAPSHOT_*` 的退出码；后端 `{"error":{code,message}}` 原样保留 |
| 回退 | 错误层独立，可单独回退；不得回退到“所有错误退出 1” |

#### T1.3 HTTP 客户端与 base URL

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `ApiClient`：GET/POST、JSON、超时、`base_url` 拼接、`daemon.json` 发现、`status/version` 的 7878 兜底 |
| 涉及文件 | `src/cli/http.rs`、`src/cli/mod.rs` |
| 产出物 | `ApiClient::{new,get,post}`；`resolve_base_url` |
| 设计条目 | 5.3、6.8.6、6.10、10.6 |
| 完成判据 | 测试 HTTP 服务验证路径、请求体、404/400/409/500；连接失败映射 3；`status/version` 未发现实例时请求 7878 |
| 回退 | 保留 `--base-url` 显式路径；发现逻辑失败时不影响显式地址 |

#### T1.4 输出层

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `print_json`、`print_yaml`、`print_table`、`format_ms`、`format_duration_ms`；表格不换行、不截断；动作命令输出 `{"ok":true}` 或后端结果 |
| 涉及文件 | `src/cli/output.rs` |
| 产出物 | 统一输出函数与单测 |
| 设计条目 | 5.4、6.2、6.6、6.8.6 |
| 完成判据 | 单测覆盖中文内容、空列表、长文本、毫秒时间、耗时格式；JSON 列表含 `index` |
| 回退 | 输出层无状态，可单独回退；不得改成静默丢弃字段 |

### 2.2 M2 快照与锁

#### T2.1 跨平台文件锁

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `FileLock`：Windows `LockFileEx`、Unix `flock`；100ms 重试、5 秒超时；`Drop` 解锁；`daemon.lock` 支持 `timeout=0` |
| 涉及文件 | `src/lock.rs`、`Cargo.toml`（windows-sys features） |
| 产出物 | `FileLock::acquire(path, timeout)`；锁超时错误 |
| 设计条目 | 5.9、6.5、10.3 |
| 完成判据 | Windows 单元测试：同进程二次加锁阻塞、跨进程加锁阻塞、5 秒超时；Linux `cargo check` 通过（不验收运行） |
| 回退 | 锁模块独立；失败时回退本任务，不允许无锁发布 |

#### T2.2 原子写与路径工具

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `write_atomic`：临时文件 + `sync_all`；Unix `rename`；Windows `MoveFileExW(MOVEFILE_REPLACE_EXISTING\|MOVEFILE_WRITE_THROUGH)`；实现目录创建、绝对路径校验 |
| 涉及文件 | `src/fsutil.rs`、`Cargo.toml` |
| 产出物 | `write_atomic`、`ensure_absolute`、`ensure_parent` |
| 设计条目 | 5.9、6.5、10.3 |
| 完成判据 | 写入后内容完整；覆盖已存在文件成功；异常中断不留下目标半文件；相对路径被拒绝 |
| 回退 | 独立工具模块；失败时保留旧文件不动 |

#### T2.3 列表快照

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `Snapshot`/`SnapshotItem`/`Kind`；`acquire` 获取资源锁，调用方在锁内拉取、筛选、写盘；`resolve_index` 在锁内读快照；`load` 校验 schema/kind/index/baseUrl；五类文件名与锁文件；JSON 字段 `camelCase`；`summary` 按类型保存列表摘要 |
| 涉及文件 | `src/cli/snapshot.rs` |
| 产出物 | `acquire`、`with_lock`、`save`、`load`、`resolve_index`、路径函数 |
| 设计条目 | 5.5、6.2、6.6、7.1 |
| 完成判据 | `client/op/workflow/job/runs` 五类文件正确；JSON 为 `schemaVersion/baseUrl/createdAtMs`；`total==items.len()`；`index` 连续；缺失/损坏/baseUrl 不一致分别报 2/1/8 |
| 回退 | 快照目录可删除重建；不得回退为“序号来自实时列表” |

#### T2.4 实体、Run、Node 解析

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `resolve_entity`、`resolve_run`：实体纯数字短串按序号、32 位 ID 直接查、其他按名称再 ID；Run 只接受序号或 32 位 ID，名称退出 2；`--node` 在 `runs get` 内校验 stepId |
| 涉及文件 | `src/cli/resolve.rs`、`src/cli/snapshot.rs` |
| 产出物 | 两类解析函数与错误分支；Node 校验在 `runs get` 内 |
| 设计条目 | 5.6、6.4、6.6、6.8.2、6.8.3、10.4 |
| 完成判据 | 单测覆盖序号 1/越界/0、名称、ID、纯数字名称、Run 序号；集成覆盖分页序号；Node 不存在手工检查；错误码 2/7/8 正确 |
| 回退 | 解析层独立；失败时保留名称/ID 路径，序号路径关闭并提示 |

### 2.3 M3 实体命令

#### T3.1 Client 组

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `client list/get/import/export`；列表筛选与快照；详情 JSON/YAML；导入 `{yaml}`；导出写 YAML 文件 |
| 涉及文件 | `src/cli/commands/entity.rs`、`src/cli/mod.rs` |
| 产出物 | `client` 子命令完整接线 |
| 设计条目 | 5.7、6.6、6.8.5、7.4 |
| 完成判据 | 对测试服务验证 GET/POST 路径、请求体、列表列、`index`、导出文件内容、`--force` 拒绝覆盖 |
| 回退 | 只回退 Client 分支；不影响 OP/Workflow/Job |

#### T3.2 OP 组

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `op list/get/run/import/export`；`run` 支持 `--client`（名称/ID/序号）、`--inputs`/`--inputs-file`、`--workspace`、`--wait` |
| 涉及文件 | `src/cli/commands/entity.rs` |
| 产出物 | `op` 子命令完整接线 |
| 设计条目 | 5.7、6.3、6.6、7.5 |
| 完成判据 | 请求体 `{clientId,inputs,workspace?}`；`run` 默认返回 `{runId}`；`--wait` 成功/失败/超时退出码 0/4/4 |
| 回退 | 只回退 OP 分支；保留 Client 功能 |

#### T3.3 Workflow 组

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `workflow list/get/run/import/export`；`run` 支持 `--inputs`/`--inputs-file`、`--workspace`、`--wait`；导入导出 ZIP Base64 |
| 涉及文件 | `src/cli/commands/entity.rs` |
| 产出物 | `workflow` 子命令完整接线 |
| 设计条目 | 5.7、6.4、6.8、7.5 |
| 完成判据 | 请求体 `{inputs,workspace?}`；ZIP 往返可导入；`needsUpdate` 错误保留后端 code |
| 回退 | 只回退 Workflow 分支；Client/OP 不受影响 |

#### T3.4 Job 组

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `job list/get/run/enable/disable/import/export`；导入导出 ZIP Base64；列表显示启用状态与目标 |
| 涉及文件 | `src/cli/commands/entity.rs` |
| 产出物 | `job` 子命令完整接线 |
| 设计条目 | 5.7、6.7、6.8、7.5 |
| 完成判据 | `run` 请求体 `{}`，只接受 `--wait`；`enable/disable` 更新 `enabled`；ZIP 往返成功 |
| 回退 | 只回退 Job 分支；调度器不变 |

#### T3.5 执行与等待共用逻辑

| 项 | 内容 |
| --- | --- |
| 任务 | 抽出 `execute_and_maybe_wait`：投递、轮询、终态判断、失败/取消/超时退出 4；`op/workflow/job` 共用 |
| 涉及文件 | `src/cli/commands/entity.rs`、`src/cli/error.rs` |
| 产出物 | 共用执行函数与单测 |
| 设计条目 | 5.7、6.4、6.8.1、6.6、10.6 |
| 完成判据 | 成功/失败/取消/超时四种路径；默认不轮询；`--wait` 才轮询；轮询间隔 500ms |
| 回退 | 共用函数回退为三个命令各自实现，不改变对外契约 |

### 2.4 M4 Runs 命令

#### T4.1 `runs list`

| 项 | 内容 |
| --- | --- |
| 任务 | 实现全量拉取、本地筛选、按开始时间倒序、快照、分页、`--all`、表格/JSON/YAML 输出；筛选字段与后端 `runs_export` 一致 |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | `runs list` 与 `RunsListArgs` |
| 设计条目 | 5.8、6.6、6.8.2、7.3 |
| 完成判据 | 实现 8 个筛选字段；集成/手工覆盖枚举非法值退出 2、分页不改变快照序号、`--all`、默认 20 条、`--page>=1`、`--page-size 1..=1000`、JSON/YAML 含 `page/pageSize`；筛选字段组合已覆盖（`test_cli.py::test_cli_runs_all_filters`） |
| 回退 | 只回退 Runs 查询分支；快照基础不变 |

#### T4.2 `runs get` 与 Node 详情

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `runs get <runId\|序号>`；`--node <stepId>` 先查 Run 再查该 step 记录，输出 `{runId,step,records}`；`--format` |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | Run 详情与 Node 详情 |
| 设计条目 | 5.8、6.8.3、7.3 |
| 完成判据 | 完整 Run 含 `steps`；Node 记录按 `activationSeq/retrySeq` 倒序；不存在的 stepId 退出 7 |
| 回退 | 只回退 Node 分支；完整 Run 详情保留 |

#### T4.3 `runs rerun`

| 项 | 内容 |
| --- | --- |
| 任务 | 实现整条 Run 重跑；支持 `--wait`；不提供失败步骤 `retry` |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | `runs rerun` |
| 设计条目 | 5.8、6.8.4、7.3 |
| 完成判据 | 请求体 `{}`；返回新 `runId`；`--wait` 终态判断与退出码正确；无 `retry` 子命令 |
| 回退 | 只回退 rerun 分支；list/get 不受影响 |

#### T4.4 `runs terminate`

| 项 | 内容 |
| --- | --- |
| 任务 | 实现普通终止、`--yes`、`--force`；非交互未 `--yes` 退出 2；`--force` 优先 |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | 终止命令与确认逻辑 |
| 设计条目 | 5.8、6.8.5、7.3 |
| 完成判据 | 交互输入 `YES` 才发请求；`--yes` 跳过；`--force` POST `{force:true}`；非 TTY 未 `--yes` 不发请求 |
| 回退 | 只回退终止分支；不影响强制终止后端 |

#### T4.5 `runs export`

| 项 | 内容 |
| --- | --- |
| 任务 | 实现筛选 + 后端导出；拆分目录/文件名；本地存在拒绝与 `--force`；输出后端 `filePath` 与远程提示 |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | `runs export` |
| 设计条目 | 5.8、6.8.6、7.3 |
| 完成判据 | 请求体 `{filters,filePath,fileName}`；本地已存在退出 8；成功后打印 `filePath/count/detailCount`；远程地址提示 |
| 回退 | 只回退导出分支；列表/详情不受影响 |

### 2.5 M5 daemon 管理

#### T5.1 实例文件、锁与 PID 校验

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `InstanceInfo` 读写删；`daemon.lock` 先获取；`daemon.json` 仅发现；PID 存活 + 进程映像 + `daemon.lock` 占用校验；`FileLock::try_acquire` 用于发现 |
| 涉及文件 | `src/instance.rs`、`src/lock.rs`、`src/process.rs`（复用 `probe_identity`） |
| 产出物 | `InstanceInfo::{read,write,remove}`、`discover`、`validate_pid`、`FileLock::try_acquire` |
| 设计条目 | 5.3、5.9、5.10、5.11、6.5、6.9、7.2.1 |
| 完成判据 | 正常写入/读取/删除；PID 复用但映像不符判陈旧；映像正确但锁空闲也判陈旧；锁被占用返回冲突 |
| 回退 | 实例模块独立；失败时保留显式 `--base-url` 路径 |

#### T5.2 daemon 启动迁移

| 项 | 内容 |
| --- | --- |
| 任务 | 把 `run_daemon/build_db_pool/init_logging/dirs_home` 迁到 `daemon.rs`/`fsutil.rs`；启动顺序改为“拿锁 → 检查残留实例 → 初始化 → 绑定 listener → 写 `daemon.json` → serve” |
| 涉及文件 | `src/daemon.rs`、`src/main.rs`、`src/fsutil.rs` |
| 产出物 | `daemon::run`、`daemon::default_run_dir` |
| 设计条目 | 5.11、6.9、7.2.1、13.1 |
| 完成判据 | `start` 正常启动；`daemon.json` 字段正确；写 `daemon.json` 失败时关闭 listener、返回 5、不残留半文件；重复启动退出 5；`src/tests/main.rs` 迁移后通过 |
| 回退 | 保留旧 `run_daemon` 直至新路径通过；失败时整体回退本任务 |

#### T5.3 优雅退出与调度器停止

| 项 | 内容 |
| --- | --- |
| 任务 | `App` 增加 `shutdown: watch::Sender<bool>`；`spawn_scheduler` 增加 select 退出分支；`serve` 与 scheduler 各持一个 `Receiver` clone；退出时停调度器、等在途 Run 最多 30 秒、删除 `daemon.json` |
| 涉及文件 | `src/engine.rs`、`src/daemon.rs`、`src/main.rs`、`src/tests/engine.rs` |
| 产出物 | 可停止的调度器；优雅退出流程 |
| 设计条目 | 5.11、6.9、10.2 |
| 完成判据 | Ctrl+C 后 30 秒内退出；无新调度；无新 Run；`daemon.json` 删除；测试构造的 `App` 全部补 `shutdown` |
| 回退 | 保留原无限循环调度器；回退后必须恢复 `daemon.json` 清理逻辑 |

### 2.6 M6 Windows 服务

#### T6.1 安装、卸载与事件日志

| 项 | 内容 |
| --- | --- |
| 任务 | 实现 `install-service/uninstall-service`：`install` 接收 `run_dir/host/port/name` 原始值；`ServiceInfo` 写 exe 绝对路径、`service --name <name>` 参数、LocalSystem、AutoStart；失败动作三次重启；注册 Application 事件源；`uninstall` 先 stop 再 delete；事件日志封装 |
| 涉及文件 | `src/service.rs`、`Cargo.toml` |
| 产出物 | 安装/卸载命令；`--name` 原样写入 ImagePath |
| 设计条目 | 5.12、6.10、7.2.2、7.5、12.1 |
| 完成判据 | 非 Windows 退出 6；管理员环境安装后 `sc qc` 名称、ImagePath（含 `--name`）正确；相对 `-c` 退出 2；非法服务名退出 2；重复安装报错；卸载保留运行目录；事件日志可查 |
| 回退 | 服务模块独立；回退不影响 daemon 与 CLI 查询 |

#### T6.2 SCM 分派与停止处理

| 项 | 内容 |
| --- | --- |
| 任务 | `service_dispatcher::start` + `define_windows_service!`；`service_main` 解析参数、注册 Stop/Shutdown、运行 `daemon::run`、上报状态；`run_dispatcher` 接收 `name`，默认 `ai-automation`，用该名称调用分派 |
| 涉及文件 | `src/service.rs`、`src/main.rs` |
| 产出物 | Windows 服务入口 |
| 设计条目 | 5.12、6.10、7.2.2 |
| 完成判据 | `sc start/stop ai-automation-test` 正常；StopPending 后 Stopped；`daemon.json` 删除；服务日志有启动/停止记录 |
| 回退 | 保留 `install/uninstall`，回退 dispatcher；服务安装后不启动 |

#### T6.3 非 Windows 占位

| 项 | 内容 |
| --- | --- |
| 任务 | 非 Windows 下 `install-service/uninstall-service/service` 返回 `SERVICE_ERROR`（退出 6），不引用 Windows API |
| 涉及文件 | `src/service.rs`、`src/cli/mod.rs` |
| 产出物 | 平台条件编译 |
| 设计条目 | 5.12、10.2、13.3 |
| 完成判据 | `cargo check --target x86_64-unknown-linux-gnu` 通过（仅编译）；非 Windows 运行退出 6 |
| 回退 | 条件编译失败时先修依赖 feature，不删除 Windows 实现 |

### 2.7 M7 测试与验收

#### T7.1 单元测试

| 项 | 内容 |
| --- | --- |
| 任务 | 为 `cli::error/http/output/snapshot/resolve`、`lock`、`fsutil`、`instance` 补单测；覆盖错误码、原子写、锁超时、序号边界、连接失败映射 |
| 涉及文件 | `src/tests/cli.rs`、各模块 `#[cfg(test)]` |
| 产出物 | 单元测试 |
| 设计条目 | 14.2 |
| 完成判据 | `cargo test` 通过；`src/tests/cli.rs` 的 11 个用例覆盖上述模块；测试不依赖真实 daemon |
| 回退 | 测试代码可单独回退；不得删除失败用例来通过 |

#### T7.2a 集成测试：测试服务与实体命令

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `tests/ui/test_cli.py` 启动真实后端，覆盖 CLI/CMD、SNAP、RES、IO 的 P0 主路径（Client CRUD/序号、缺快照/越界、导出覆盖拒绝、无 daemon、单实例、OP 执行、runs 导出、相对路径拒绝、列表格式/分页） |
| 涉及文件 | `tests/ui/test_cli.py`、`tests/ui/conftest.py` |
| 产出物 | 真实 exe + 临时运行目录的集成测试 |
| 设计条目 | 14.3 |
| 完成判据 | `test_cli.py` 全绿；快照/序号断言可复现；重复执行无残留进程、端口、锁 |
| 回退 | 测试服务独立；失败用例标记需求缺陷，不修改断言迁就实现 |

#### T7.2b 集成测试：Runs、错误码与 daemon

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `tests/ui/test_cli.py` 覆盖 Runs 执行、失败重跑、普通终止 8 + 强制终止 0、runs 导出；Rust 单测覆盖连接失败 3、快照缺失 2/越界 7 |
| 涉及文件 | `tests/ui/test_cli.py`、`src/tests/cli.rs` |
| 产出物 | Runs/错误码/daemon 主路径测试 |
| 设计条目 | 14.3 |
| 完成判据 | 上述用例通过；无残留进程、端口、锁；`daemon.json` 清理正确 |
| 回退 | 按用例分组回退；daemon 用例失败不得删除断言 |

#### T7.3 全量回归

| 项 | 内容 |
| --- | --- |
| 任务 | 执行 `cargo test`、UI Playwright 全量；核对 `status/version` 输出不变、无参数等价 `start`、`run` 别名移除 |
| 涉及文件 | 无代码改动 |
| 产出物 | 回归记录 |
| 设计条目 | 14.4、13.2 |
| 完成判据 | Rust `197 passed`；新增 CLI 集成 `30 passed`；`status/version` 输出与改动前一致；旧脚本 `run` 退出 2；既有 UI Playwright 共 204 个用例按文件分组全部通过（单进程全量运行偶发停住，已按文件分组验证，未虚标单进程全绿） |
| 回退 | 任一回归失败则回到对应任务修复；不得跳过 UI |

#### T7.4 手工验收

| 项 | 内容 |
| --- | --- |
| 任务 | 在 Windows 管理员环境安装/启动/停止/卸载服务；验证事件日志、`daemon.json` 清理、在途 Run 等待；验证远程导出提示 |
| 涉及文件 | 无代码改动 |
| 产出物 | 手工验收记录（命令、输出、截图或日志路径） |
| 设计条目 | 14.4、12.1、13.3 |
| 完成判据 | 安装、启动、停止、卸载全部成功；服务日志有记录；无残留服务与 `daemon.json`；当前状态：人工待验证，未执行（见 T7.4.1） |
| 回退 | 服务验收失败则停用服务功能，保留 CLI 查询与 daemon 前台运行 |

#### T7.4.1 人工待验证记录（Windows 服务）

- 状态：**人工待验证，未执行**（2026-12-09，按用户要求跳过自动执行）。
- 原因：安装/卸载 Windows 服务需要管理员权限，并会写入 SCM 与事件源注册表，不在本轮自动验收范围。
- 待执行命令：
  1. 管理员 PowerShell 执行 `ai-automation install-service --name ai-automation-test -c <临时运行目录> --host 127.0.0.1 --port 7878`。
  2. `Get-Service ai-automation-test` 确认状态；`Start-Service` / `Stop-Service` / `Get-Service` 检查 StopPending 与最终状态。
  3. `ai-automation status -c <临时运行目录>` 确认 `daemon.json` 写入与清理。
  4. 事件查看器检查 Application 日志来源 `ai-automation`；检查运行目录下 `logs/ai-automation.log`。
  5. `ai-automation uninstall-service --name ai-automation-test`，确认服务消失、运行目录按设计保留。
- 通过标准：安装/启动/停止/卸载成功；无残留服务；`daemon.json` 在停止后清理；事件日志有启动/停止记录；StopPending 不超过 30 秒。
- 验收记录：待填写（执行人、日期、命令输出、事件日志截图/路径、临时运行目录、是否已清理）。

#### T7.4.2 人工核对记录（V3 非自动化项）

- 状态：**人工待核对，未执行**（2026-12-09，人工核对记录）。
- 范围：
  1. `DAEMON-06`：启动 daemon 并制造 running Run，真实控制台 Ctrl+C，确认 30 秒内退出、`daemon.json` 删除、无残留进程。
  2. `RUN-13/RUN-14`：真实交互终端执行 `runs terminate <序号>`，输入 `YES`；以及可正常终止的 Run 上执行 `--yes`，确认打印 runId/名称/状态、发送 `force:false` 请求并按结果退出。
  3. `SKILL-01/02/04/05`：按 `skills/ai-automation-cli/SKILL.md` 验证 PATH 优先、PATH 缺失走 `C:\develop\ai-automation\ai-automation.exe`、命令覆盖与序号/终止/导入导出说明。
- 原因：`RUN-13` 需要 TTY 判断与真实控制台输入；`DAEMON-06` 需要真实控制台信号；Skill 文档需要人工按片段执行核对；`SVC-01/02/04/05` 已在 T7.4.1 单独记录。
- 通过标准：控制台退出与清理符合设计；交互确认流程正确；Skill 命令示例与 `--help` 一致，PATH/回退行为符合 SKILL-01/02。
- 验收记录：待填写（执行人、日期、命令与输出、Skill 截图或路径、是否残留进程）。

#### T7.4.3 P1/P2 非阻塞遗留

- 状态：**已记录，非阻塞**（`test-case.md` 通过标准允许 P1 遗留、P2 手工验收）。
- 遗留用例：`API-01`、`LOCK-02`、`DAEMON-05/07/08`、`SVC-03/06`、`ERR-05/06/08`、`REG-02`、`SKILL-03`。
- 说明：P0 自动化主路径已通过；上述项不影响 CLI 主流程，后续按版本迭代补测。

#### T7.6 项目 Skill `ai-automation-cli`

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `skills/ai-automation-cli/SKILL.md` 编写 CLI 使用说明；按 PATH → release 脚本 `$DstExe` 部署绝对路径 → 报错 的顺序解析可执行文件；覆盖五组命令、序号/快照、输出、执行、导入导出、运行控制与 Windows 服务；按最终 `--help` 校对示例 |
| 涉及文件 | `skills/ai-automation-cli/SKILL.md` |
| 产出物 | 可被 Agent 直接读取执行的 Skill |
| 设计条目 | 5.15、7.7 |
| 完成判据 | SKILL-01～SKILL-05 通过；PATH 存在时优先；PATH 缺失时调用 `C:\develop\ai-automation\ai-automation.exe`；两者缺失明确报错；命令示例与 `ai-automation.exe --help` 一致 |
| 回退 | 回退 `skills/ai-automation-cli` 目录；不影响 CLI 代码与既有功能 |

#### T7.5 文档同步与审核

| 项 | 内容 |
| --- | --- |
| 任务 | 按实现结果回写 `design.md` 的接口/字段差异；同步 `proposal.md` 验收标准；更新 `docs/SUMMARY.md`（若需）；将 Skill 纳入审核范围；执行三轮文档审核 |
| 涉及文件 | 需求目录五份文档、`skills/ai-automation-cli/SKILL.md`、`docs/SUMMARY.md` |
| 产出物 | 一致的文档集与 Skill；`validation.md` 在无未解决项后按规则删除 |
| 设计条目 | 16、5.15、7.7 |
| 完成判据 | 连续 3 轮审核无问题；文档间编号、字段、错误码一致；Skill 与 `--help` 一致 |
| 回退 | 文档改动可单独回退；不得删除需求内容来消除不一致 |

## 3. 任务粒度与执行规则

- 每个任务一轮内完成：只改一个模块或一组命令，能单独编译、单独测试、单独回退。
- 每个任务结束必须执行对应完成判据；未通过不得进入下一个任务。
- 不自动 `git commit` / `git push`；全部改动留在工作区，等用户明确指令。
- 终端命令默认直接执行；涉及删除运行目录、卸载服务、停止进程的操作只在测试目录/测试服务名上执行。
- 所有命令在本机 Windows 执行；Linux 仅做 `cargo check` 编译验证，运行验收记为遗留事务。

## 4. 实现顺序与依赖

```text
M1: T1.1 -> T1.2 -> T1.3 -> T1.4
M2: T2.1 -> T2.2 -> T2.3 -> T2.4
M3: T3.1 -> T3.2 -> T3.3 -> T3.4 -> T3.5
M4: T4.1 -> T4.2 -> T4.3 -> T4.4 -> T4.5
M5: T5.1 -> T5.2 -> T5.3
M6: T6.3 -> T6.1 -> T6.2
M7: T7.1 -> T7.2a -> T7.2b -> T7.3 -> T7.4 -> T7.6 -> T7.5

关键路径：M1 -> M2 -> M3 -> M4 -> M5 -> M6 -> M7
```

| 任务 | 前置 | 外部依赖 | 可并行说明 |
| --- | --- | --- | --- |
| T1.1 | 无 | clap 已存在 | 无 |
| T1.2 | T1.1 | 无 | 与 T1.3 可并行编码，但按序验收 |
| T1.3 | T1.1 | 测试 HTTP 服务 | 与 T1.4 可并行编码 |
| T1.4 | T1.1 | 无 | 与 T1.3 可并行编码 |
| T2.1 | T1.2 | Windows API / libc | 与 T2.2 可并行编码 |
| T2.2 | T1.2 | 无 | 与 T2.1 可并行编码 |
| T2.3 | T2.1、T2.2、T1.3 | 无 | 无 |
| T2.4 | T2.3、T1.3 | 无 | 无 |
| T3.1～T3.4 | T2.4、T1.4 | 测试服务 | 四组命令可并行编码，按 Client→OP→Workflow→Job 验收 |
| T3.5 | T3.2 | 无 | 无 |
| T4.1 | T3.5、T2.4 | 测试服务 | 无 |
| T4.2～T4.5 | T4.1 | 无 | 可并行编码，按 get→rerun→terminate→export 验收 |
| T5.1 | T1.2、T2.1 | 无 | 无 |
| T5.2 | T5.1 | 端口、运行目录 | 无 |
| T5.3 | T5.2、T3.5 | 无 | 无 |
| T6.3 | T1.1 | 交叉编译 target | 可提前 |
| T6.1 | T5.3、T6.3 | 管理员权限 | 无 |
| T6.2 | T6.1 | 管理员权限 | 无 |
| T7.1 | M1、M2 | 无 | 可随模块补测 |
| T7.2a | M3、M4 | 测试服务 | 无 |
| T7.2b | T7.2a、M4、M5 | 测试服务 | 无 |
| T7.3 | T7.2b | UI 测试环境 | 无 |
| T7.4 | T6.2、T7.3 | 管理员权限 | 无 |
| T7.6 | T7.4、T7.3 | 部署路径存在 | 无 |
| T7.5 | T7.6 | 无 | 无 |

## 5. 完成判据与命令

| 阶段 | 命令 | 通过标准 |
| --- | --- | --- |
| 编译 | `cargo check` | 无 error；warning 记录并处理 |
| 单元测试 | `cargo test` | 全绿；新增模块用例被执行 |
| CLI 帮助 | `cargo run -- --help`；`cargo run -- <组> --help` | 命令、参数、默认值完整 |
| 快照 | `cargo run -- client list`；检查 `<run>/.cli-temp/client-list.json` | `index` 连续、`total` 正确、无临时文件 |
| 锁 | 两个 PowerShell 进程同时执行 `runs list` | 同资源串行；不同资源并行；6 秒占用退出 8 |
| 执行 | `op run ...`；`op run ... --wait` | 默认返回 runId；`--wait` 终态与退出码正确 |
| Runs | `runs list/get/rerun/terminate/export` | 筛选、Node、确认、导出全部符合 `test-case.md` |
| daemon | `start`；`status`；Ctrl+C | 单实例、自动发现、30 秒内退出、`daemon.json` 删除 |
| 服务 | 管理员 `install-service`；`sc start/stop`；`uninstall-service` | 安装/启动/停止/卸载成功；事件日志有记录 |
| 回归 | `cargo test`；UI Playwright | 全绿 |
| Skill | 按 `SKILL.md` 片段执行 `version`；PATH 命中/缺失各一次 | PATH 存在时调用 PATH；缺失时调用 `C:\develop\ai-automation\ai-automation.exe`；两者缺失明确报错 |
| 文档 | 三轮审核 | 连续 3 次无问题 |

## 6. 回退与风险

| 风险 | 影响 | 回退/缓解 |
| --- | --- | --- |
| Windows 文件锁 API 不可用或行为异常 | 同资源并发写坏快照 | 保留锁模块单测；回退到上一提交单独修锁；不允许无锁发布 |
| `MoveFileExW` 覆盖失败 | 快照更新失败 | 保留旧快照；报内部错误退出 1；修原子写实现 |
| `App` 增加 `shutdown` 破坏测试构造 | 编译失败 | T5.3 一次性补 3 处测试构造；失败则回退 T5.3 |
| 调度器 select 退出引入竞态 | 退出卡住或重复调度 | 只保留 `shutdown.changed()` 分支；加停止标志测试；失败回退 T5.3 |
| 服务安装需管理员权限 | 自动化测试无法覆盖 | 非 Windows/非管理员路径自动化；真实安装手工验收；失败停用服务功能 |
| `list` 持锁期间网络慢 | 同资源命令 5 秒后失败 | 快照写入在拉取后立即完成；错误提示重试；不扩大锁范围到输出 |
| 远程导出路径误导 | 用户找不到文件 | 输出后端 `filePath` 并提示文件在后端机器；不自动下载 |
| 纯数字名称与序号冲突 | 误操作 | 文档与错误提示要求改用 ID；单测覆盖 |
| PATH 中同名 exe 为旧版 | Skill 调用旧命令失败 | Skill 先执行 `version`；版本不符提示并由调用方确认改用绝对路径 |
| 部署路径不存在 | Skill 无法调用 | 明确报错并提示执行 `.build/release.ps1`；不回退 debug 或直接 HTTP |

## 7. 范围排除

- 不新增 Client / OP / Workflow / Job 的创建、修改、删除命令。
- 不提供失败步骤 `retry` 子命令；只做整条 Run 重跑。
- 不保留通用 `run / export / import` 命令。
- 不做 Linux systemd 服务；Linux 平台验收记为遗留事务。
- 不做远程文件下载；`runs export` 只导出到后端机器路径。
- 不修改 UI 页面；只保证既有 UI 回归。
- 不引入新的前端构建链或数据库迁移。
- 不把 Skill 做成 CLI 包装器或新增运行时依赖；Skill 只描述调用方式。

## 8. 追溯关系

| 里程碑 | proposal 目标 | design 章节 | 用例 | 测试 |
| --- | --- | --- | --- | --- |
| M1 | 目标 1、2、6；验收 1、2、3、17 | 4、5.1～5.4、13 | UC-CLI-01、02、05、17、18 | CLI-01、CMD-01、OUT-01～04、REG-01～03 |
| M2 | 目标 3；验收 4、5、6、7、8、18、19 | 5.5、5.6、5.9、6.2、6.4～6.6 | UC-CLI-02、03、04、05、14 | SNAP-01～07、LOCK-01～03、RES-01～06 |
| M3 | 目标 1；验收 9、10、13、14、16 | 5.7、6.3、6.4、6.7、7.4、7.5 | UC-CLI-03、05、06、07、08、09 | RUN-01～05、IO-01～06 |
| M4 | 目标 1、4；验收 11、12、13、15 | 5.8、6.8、7.3 | UC-CLI-04、10、11、12、13 | RUN-06～15 |
| M5 | 目标 5；验收 2、3、19 | 5.10、5.11、6.5、6.9、7.2.1 | UC-CLI-01、16、18 | DAEMON-01～08 |
| M6 | 目标 6；验收 17 | 5.12、6.10、7.2.2、12.1 | UC-CLI-15、16、17 | SVC-01～06 |
| M7 | 全部验收标准 | 14、16、5.15、7.7 | 全部 | 全部、SKILL-01～SKILL-05 |

## 补充（2026-12-10）

### 1. 增量里程碑

| 编号 | 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- | --- |
| M8 | 运行中 Node 查询对齐实时契约 | `runs get --node` 运行中查实时结果，终态查 step 记录接口 | `src/cli/commands/runs.rs`、测试、文档、Skill | 统一 `status/result` 输出；运行中含实时输出，完成后含完整结果；不暴露来源；回归全绿 |

### 2. 增量任务

#### T8.1 文档同步

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `proposal.md`、`design.md`、`use-case.md`、`test-case.md` 追加 2026-12-10 补充节；更新 `skills/ai-automation-cli/SKILL.md` 的 `runs get --node` 说明；新增 `validation.md` 留存校验结论 |
| 涉及文件 | 本需求目录文档、`skills/ai-automation-cli/SKILL.md` |
| 产出物 | 增量需求、设计、用例、测试、Skill 口径一致 |
| 设计条目 | 补充 1～7 |
| 完成判据 | 新增行为在五份文档均有落点；旧口径以“补充节替代”写明；无新增后端接口描述 |
| 状态 | 已完成 |

#### T8.2 CLI 运行中 Node 分支

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `src/cli/commands/runs.rs` 实现 `latest_step_record`、`read_live_output`、`node_result`；`runs get --node` 先调 step 记录查询接口取状态，再按状态选择实时输出接口或 step 记录查询接口；`OUTPUT_NOT_FOUND` 与终态竞态再调 step 记录查询接口 |
| 涉及文件 | `src/cli/commands/runs.rs` |
| 产出物 | 统一 Step 结果：`status/activationSeq/retrySeq/result/stderr/hasMore/records`；不返回 `source/live` |
| 设计条目 | 补充 2～6 |
| 完成判据 | 运行中 `result` 含实时 stdout；已完成 `result` 含 `rawOutput` 且 `records` 完整；数据来源不外露；参数错误/404/5xx 退出码不变；单函数不超过 120 行 |
| 状态 | 已完成 |

#### T8.3 测试

| 项 | 内容 |
| --- | --- |
| 任务 | 在 `src/tests/cli.rs` 增加 `latest_step_record` 单测；在 `tests/ui/test_cli.py` 增加长任务运行中 `--node` 实时输出、完成后 step 记录回退用例 |
| 涉及文件 | `src/tests/cli.rs`、`tests/ui/test_cli.py` |
| 产出物 | 实时分支与步骤记录接口分支自动化用例 |
| 设计条目 | 补充 7 |
| 完成判据 | 运行中断言 `status=waiting/running` 且 `result` 含标记；完成后断言终态 `status`、`result` 含完整标记且 `records` 非空；输出无 `source/live`；不存在的 stepId 退出 7 |
| 状态 | 已完成 |

#### T8.4 回归与验证

| 项 | 内容 |
| --- | --- |
| 任务 | 执行 `cargo check --all-targets`、`cargo test`、相关 CLI 集成测试；核对 `runs get` 无 `--node` 输出不变；回写任务状态与 `validation.md` |
| 涉及文件 | `tasks.md`、`validation.md` |
| 产出物 | 测试记录与增量校验结论 |
| 设计条目 | 补充 7 |
| 完成判据 | 编译通过；新增用例通过；既有 CLI/Rust 用例无回归；验证方式与结果写入 `validation.md` |
| 状态 | 已完成 |

#### T8.5 代码审查与修复

| 项 | 内容 |
| --- | --- |
| 任务 | 按任务覆盖、文档一致、边界异常、兼容性、风格约束、用例可执行性逐项审查；修复阻断与建议项 |
| 涉及文件 | 本次改动文件 |
| 产出物 | 审查结论与修复记录 |
| 设计条目 | 补充 2～7 |
| 完成判据 | 无阻断项；建议项已修复或记录；审查结论写入 `validation.md` |
| 状态 | 已完成 |

### 3. 增量追溯

| 需求条目 | 设计章节 | 用例 | 测试 |
| --- | --- | --- | --- |
| 运行中先查实时结果 | 补充 2、3 | UC-CLI-20 | RUN-16 |
| 终态查 step 记录 | 补充 2、5 | UC-CLI-20 | RUN-17 |
| 输出统一、不暴露来源 | 补充 4、6 | UC-CLI-20 | RUN-16、RUN-17 |
| 错误码不变 | 补充 5 | UC-CLI-20 | RUN-09、ERR-01～ERR-03 |
| Skill 说明同步 | 补充 1 | UC-CLI-19 | SKILL-05 |
