# AGENTS.md — ai-automation 项目规范

本文件只补充**本项目特有**的工程事实与约束。需求归档、换行符、函数长度、Git 授权与推送等通用规则以全局规范 `~/.dsh/AGENTS.md` 为准；两者冲突时以全局规范为准，本文件不重复其条款。

## 1. 项目是什么

单机运行的 AI 自动化编排 daemon：Rust + axum 提供 HTTP API 与静态页面，SQLite 存配置与运行历史，进程内调度器按 cron 触发 Job，Executor 调用本地 CLI（bash / python / powershell / prompt 类客户端）执行 OP。

- 仓库根即 Cargo 工程，二进制名 `ai-automation`，`edition = 2021`。
- 无前端构建链（无 npm / 无打包器）：页面是 `resource/ui/` 下的静态 HTML + 原生 JS，改完刷新即可，不要引入构建步骤。
- 交付物是**单二进制 + 自带资源**：UI 与包装脚本在编译期嵌入，启动时还原到 exe 同级 `.automation/`。

## 2. 构建、运行、测试

```powershell
cargo build                 # 调试构建
cargo build --release       # 发布构建
cargo test                  # 全部 Rust 单元测试（当前 109 条）
cargo run -- start          # 启动，默认端口 7878
cargo run -- start -c D:\tmp\wf --port 7899 --static resource/ui
```

- **产物位置不在仓库内**：本机设置了 `CARGO_TARGET_DIR=D:\cargo_target`，exe 位于 `D:\cargo_target\debug|release\ai-automation.exe`。不要假设 `./target` 存在；`tests/ui/conftest.py::find_exe` 会优先读该环境变量。
- 运行目录（`-c`，默认 `~/.ai-automation`）结构固定为 `data/data.db`、`logs/`、`workspaces/`。接口返回的 `runDir` / `db_path` / `workspace_root` 一律是已展开的绝对路径，前端直接展示、不得自行拼接。
- 静态目录解析顺序（`src/main.rs::main`）：cwd 下 `.automation/ui` → `resource/ui` → `ui`，其次 exe 同级 `.automation/ui` → exe 同级；都缺失时打印 warn 并回退 `runDir/workspaces`（页面会 404）。
- UI 测试（Playwright，每个用例独立 run_dir + 端口 + SQLite）：

```powershell
cd tests\ui
pytest -q                      # 全量
pytest test_history.py -q      # 单文件
```

## 3. 分层与依赖方向

| 层 | 位置 | 职责 |
|---|---|---|
| 入口 | `src/main.rs` | 解析 CLI、建库、跑启动迁移、还原内嵌脚本、起 axum 与调度器 |
| API | `src/api/` | 路由与请求校验、错误码映射；不写业务算法 |
| 引擎 | `src/engine.rs` | Run 生命周期、DAG 推进（`drive_wf`）、调度器、并发控制 |
| 执行器 | `src/executor.rs` | 单次执行：生成 main 文件、起包装脚本、回收结果、解析出参 |
| DB 层 | `src/repo/` | 按表拆分，含行→JSON 映射、分页查询、启动迁移 |
| 编解码 | `src/io.rs` | YAML ↔ JSON、zip 打包/解包、xlsx 生成 |
| 内嵌资源 | `src/scripts.rs` | 脚本内嵌与还原 |

- 新增数据库访问放 `src/repo/<表>.rs`，由 `src/repo/mod.rs` 平铺 re-export。`engine.rs` 里存在的内联 SQL 属历史写法，不要继续扩散。
- `src/api/` 只依赖 engine / repo / executor / io；不要让 `repo` 反向依赖 `api`。
- 静态文件服务与路由 fallback 在 `src/api/static_file.rs`，新增页面不需要改路由。

## 4. 数据与接口约定

- **命名**：DB 列 `snake_case`，对外 JSON `camelCase`；转换集中在 `src/repo/*.rs` 的 `*_json` 函数（配合 `q_map` / `stx` / `txt`），不要在 API 层手拼字段。
- **列表响应**：新接口统一 `{items,total,page,pageSize}`（见 `src/api/history.rs::page_json`）。`src/util.rs::list_json` 是旧封装（`page_size`、固定 `page=1`），只用于不分页列表，新代码不要再用。
- **错误响应**：统一 `{"error":{"code","message"}}`，经 `util::err_resp` / `util::err_json` 产出；`code` 用大写蛇形（`VALIDATION_ERROR`、`CLIENT_NOT_FOUND`、`JOB_NOT_FOUND` 等），前端按 code 分支。
- **建表与迁移**：schema 唯一来源是 `resource/schema.sql`（`include_str!` 进二进制）。改表必须同时给出存量库迁移，写在 `src/repo/migrate.rs`（`try_ensure_column` / `migrate_*`）并在 `src/main.rs::main` 启动流程里调用；迁移失败只告警、不阻断启动。
- **SQLite 限制**：不能修改已有 CHECK 约束。确需变更时按 `run_node_state` 的做法处理——表为空则 DROP 后按新 schema 重建，有数据则告警跳过，绝不静默丢数据。
- **快照字段**：`step_records.client_name`、`job_runs.job_name` 是运行时刻的名称快照，只在插入时写入、之后不随源对象改名；新增同类字段沿用"写入快照 + 启动回填空值"的模式。

## 5. 执行链约束（改 Executor 前必读）

- 四类 Client 一律经包装脚本执行，调用签名固定 5 个参数：`workspace main_file stdout_file stderr_file rc_file`。脚本源码在 `resource/scripts/`，`src/scripts.rs` 用 `include_str!` 嵌入，启动时还原到 `<exe 同级>/.automation/scripts`。
- 第一层子进程 cwd 恒为脚本目录，由脚本自己 `cd` 到 workspace；不要在 Rust 侧改回 `current_dir(workspace)`。
- 入参走 stdin 协议（`INPUT_ARGS: <key>: <base64>` + `OUTPUT_NAMES`），出参走包装脚本 stdout 的 `OUTPUT_ARGS:` 行；运行结果落在 `runDir/.ai_auto_result-<executionId>/`，启动时清理残留。
- `W_AI_AUTO_*` 是保留环境变量名，`clientEnv` 不得覆盖；python 类强制 `PYTHONIOENCODING=utf-8`。
- `.ps1` 必须 CRLF + UTF-8 BOM。`scripts::encode_script` 负责剥掉 `include_str!` 带入的 BOM 并按类型重建换行，改这段逻辑要同时验证落盘脚本只有一份 BOM。
- 改执行语义（出参解析、超时、退出码判定）必须同步 `src/tests/UT-executor.md` 与对应单测；`outputs` 只装声明出参的 K/V，未声明为 `{}`，结果体现在 `rawOutput`。

## 6. 前端约定

- 页面在 `resource/ui/`：`index.html` 是入口与总览，`client/op/workflow/job/settings.html` 是各管理页，共享 `api.js`（数据访问 + 缓存 + 纯函数）与 `workflow-canvas.js/css`。
- 取数一律走 `api.js` 的 `mockFetch` 与缓存（`CLIENTS` / `OPS` / `WORKFLOWS` / `JOBS` / `RUNS` / `SETTINGS`），不要在各页面另写 fetch 与解析。
- 样式与脚本内联在页面内，沿用现有 CSS 变量；不引入外部 CDN 依赖（离线可用是硬要求）。
- 页面不得自行拼接后端路径（`runDir`、`db_path`、`workspace_root`），一律用接口下发值。

## 7. 测试约定

- 单元测试与源码同目录组织：`src/tests/**`，通过模块末尾的 `#[cfg(test)] #[path = "..."] mod tests;` 挂载。新增模块要同步加挂载与用例。
- 每个测试模块配套 `UT-*.md`（如 `src/tests/UT-engine.md`），记录用例编号、前置、步骤、预期。**新增或修改用例必须同步文档**，两边不一致视为未完成。
- UI/集成测试在 `tests/ui/`，夹具在 `tests/fixtures/`；用例内不要复用上一用例的数据库或端口。
- 最低验证门槛：`cargo test` 全绿。改动涉及接口、执行链或页面时，额外跑对应 `pytest` 文件。只跑了 Rust 单测不要声称 UI 用例通过。

## 8. 编码与格式

- 源文件一律 LF + UTF-8；`.ps1` / `.bat` 用 CRLF，`.ps1` 另需 BOM。
- 已有文件保持原有换行符风格，不因编辑而改变。
- 批量校验用仓库自带脚本：

```powershell
$env:PYTHONHOME=$null
python normalize_eol.py --dry-run    # 只报告
python normalize_eol.py              # 落盘修正
```

- 若 `python` 报 `SRE module mismatch`，是本机 `PYTHONHOME` 指向了不匹配的解释器，先 `$env:PYTHONHOME=$null` 再执行。

## 9. 不要做的事

- 不要把 `rusqlite` 改成 bundled / 自行编译 SQLite：本项目链接 Windows 自带 `winsqlite3.dll`（导入库在 `winsqlite3/`），改造会引入 gcc 依赖并破坏离线构建。
- 不要把 `resource/ui` 移回仓库根的 `ui/`，也不要改变 `.automation/` 的目录布局——`build.rs`、`main.rs`、`conftest.py` 三处都依赖它。
- 不要新增编译 warning（unused import、未使用函数等）；现有 warning 是历史遗留，新代码不叠加。
- 不要在迁移里静默丢弃用户数据；不要在未确认的情况下改写历史提交或强制推送（全局规范要求显式授权）。

## 10. 已知约束缺口

- `src/engine.rs::drive_wf` 函数体约 150 行，已超过全局规范的 120 行上限。**任何对该函数的改动都必须先按轮次推进、边决策、节点派发、终止处理拆成子函数**，不得在此基础上继续加逻辑。
- `src/main.rs::main`（117 行）接近上限，扩展启动逻辑时应先抽成 `repo::` 或独立函数（现有迁移已部分下沉到 `src/repo/migrate.rs`）。
