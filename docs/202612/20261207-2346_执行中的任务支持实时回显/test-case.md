# 执行中的任务支持实时回显 —— 测试用例

- 需求目录：`docs/202612/20261207-2346_执行中的任务支持实时回显/`
- 关联设计：`design.md`
- 输入基线：`proposal.md`《执行中的任务支持实时回显 —— 需求文档》
- 测试层级：Rust 单元/集成测试、API 集成测试、Playwright UI 测试、包装脚本长任务测试

---

## 1. 测试策略

1. **先测读取内核**：offset、UTF-8、64 KiB、reset、状态语义用临时文件直接验证。
2. **再测真实执行器**：用 30s 每秒计数脚本验证 stdout/stderr 在执行过程中可读，不等待进程结束。
3. **再测 API**：200/400/404、三元组定位、Cache-Control、清理竞态。
4. **最后测 UI**：Playwright 连接真实后端，覆盖追加、滚动、终态回退、历史切换、Workflow 下钻。
5. **包装脚本单列**：bash / Python / PowerShell / prompt 各自验证“进程未退出时文件已增长”。

测试必须覆盖 Windows 本机主路径；bash 用例在具备 bash 的环境执行，PowerShell 用例在 Windows 执行。

---

## 2. 测试环境与数据

### 2.1 后端单元/集成

- 使用独立临时 `run_dir`，每个用例创建独立 SQLite 数据库。
- 结果目录按 `design.md`《3.2 结果目录与文件路径》生成。
- 测试结束后删除临时目录；`client-test` 结果目录由用例清理。
- 30s 用例标记 `#[ignore]` 或 `long-test`，默认快速测试不运行。

### 2.2 UI

- 复用 `tests/ui/conftest.py`：每用例独立后端进程、独立端口、全新 run_dir 与 SQLite。
- 采用分层策略：
  - `test_live_output.py` 用 `page.route` 精确控制 200/400/404 时序，覆盖前端状态机分支（滚动、切记录、串页、400 提示）；
  - `test_live_output_real.py` 不拦截 API，使用真实后端 + 真实执行器，覆盖“执行中持续增长 → 终态 404 → 数据库回退”的关键链路。
- 通过 `api_request` 创建/查询 Run；通过真实页面打开 OP 详情。
- 长任务使用测试专用 OP/Client fixture，确保输出可预期。

---

## 3. 后端单元测试

### 3.1 重点用例：30s 实时读取 stdout/stderr

**用例 ID**：`UT-LIVE-30S`  
**级别**：后端长任务测试（重点）  
**自动化**：Rust `#[ignore]` / `long-test`

**目的**：证明实时接口读取逻辑能在任务执行过程中持续从 stdout、stderr 读到新值，而不是等任务结束后一次性回读。

**前置条件**：

- 已初始化唯一 `run_dir`；
- 已创建唯一 `run_id + step_id`；
- 执行器 Client 可用（Windows 用 PowerShell，POSIX 用 bash/Python）。

**测试脚本**：

```text
for i in 1..30:
    stdout: out-{i}
    stderr: err-{i}
    sleep 1s
```

**步骤**：

1. 启动真实 `executor::execute` 任务，拿到 `ExecIds` 与结果目录路径。
2. 不等待任务结束；每 500ms 调用一次 `live_output::read_stream`，分别读取 stdout/stderr。
3. 记录每个计数首次出现的耗时、offset、`hasMore`、`reset`。
4. 任务运行期间持续记录 `JoinHandle::is_finished()`。
5. 任务结束后等待 `ExecOutcome`，校验最终文件内容。

**断言**：

1. 任务启动后 3s 内，stdout 与 stderr 均至少读到 1 行完整计数。
2. 第 `i` 个计数最迟在 `i + 2s` 内可读；允许启动抖动，但不能等进程退出才出现。
3. 至少前 25 个计数在进程退出前已被读到。
4. 每次读取 offset 单调递增，不重复、不丢失。
5. 最终 stdout 包含 `out-1`…`out-30`，stderr 包含 `err-1`…`err-30`。
6. 测试失败时输出“计数 → 首次可见时间 → 是否在运行中”表，便于区分包装脚本缓存与读取接口问题。

**对应设计**：`design.md`《4.4 增量读取算法》《6 包装脚本改造》

### 3.2 增量读取用例

| 用例 ID | 场景 | 步骤 | 期望 |
|---|---|---|---|
| `UT-OFF-01` | 首次读取 | 文件写入 `abc`，offset=0 | 返回 `abc`，next=3 |
| `UT-OFF-02` | 增量读取 | 第二次带 offset=3，追加 `def` | 只返回 `def` |
| `UT-OFF-03` | 无新增 | 文件未增长，带当前 offset | 空字符串，offset 不变，`has_more=false` |
| `UT-OFF-04` | 64 KiB 上限 | 写入 100 KiB | 首次最多 64 KiB，`has_more=true`；续读不重复 |
| `UT-OFF-05` | offset 越界 | offset 大于文件长度 | `reset=true`，从 0 读 |
| `UT-OFF-06` | 文件不存在 | 目录存在但无 stdout | 空 chunk，不报错 |
| `UT-OFF-07` | 权限/IO 错误 | 文件不可读 | 返回 IO 错误，由 API 映射 500 |

### 3.3 UTF-8 边界用例

| 用例 ID | 场景 | 期望 |
|---|---|---|
| `UT-UTF8-01` | 中文跨 64 KiB 边界 | 不返回半个字符；下一次续读补齐 |
| `UT-UTF8-02` | emoji 四字节字符 | 不拆分；文本完整 |
| `UT-UTF8-03` | offset 落在半个字符 | 使用替换字符，next_offset 前进到下一字符边界，不死循环 |
| `UT-UTF8-04` | 文件末尾不完整字符 | 未完成字节不消费；文件继续增长后可读完整 |

### 3.4 记录定位与状态

| 用例 ID | 场景 | 期望 |
|---|---|---|
| `UT-REC-01` | 不传三元组 | 返回 `(activation, retry)` 最大记录 |
| `UT-REC-02` | 传完整三元组 | 精确命中 |
| `UT-REC-03` | 只传一个三元组参数 | 400 `VALIDATION_ERROR` |
| `UT-REC-04` | 终态记录 | 404 `OUTPUT_NOT_FOUND` |
| `UT-REC-05` | 无 StepRecord | 404 `STEP_NOT_FOUND` |
| `UT-REC-06` | 无 Run | 404 `RUN_NOT_FOUND` |

### 3.5 双路 reset

| 用例 ID | 场景 | 期望 |
|---|---|---|
| `UT-RESET-01` | 只有 stdout offset 越界 | 两路同时从 0 重读，`reset=true` |
| `UT-RESET-02` | 只有 stderr offset 越界 | 两路同时从 0 重读，`reset=true` |
| `UT-RESET-03` | 两路都未越界 | `reset=false`，各自增量 |

---

## 4. API 集成测试

| 用例 ID | 场景 | 请求 | 期望 |
|---|---|---|---|
| `API-LIVE-01` | 运行中，目录存在 | 正常 offset | 200，增量与 next offset 正确 |
| `API-LIVE-02` | 运行中，目录未创建 | offset=0 | 200，空增量，`status=running` |
| `API-LIVE-03` | 运行中，单文件缺失 | 正常 offset | 200，该路为空，另一路正常 |
| `API-LIVE-04` | 终态，目录仍存在 | 正常 offset | 404 `OUTPUT_NOT_FOUND`，不发文件读取 |
| `API-LIVE-05` | 终态，目录已删除 | 正常 offset | 404 `OUTPUT_NOT_FOUND` |
| `API-LIVE-06` | Run 不存在 | 任意 | 404 `RUN_NOT_FOUND` |
| `API-LIVE-07` | Step 不存在 | 任意 | 404 `STEP_NOT_FOUND` |
| `API-LIVE-08` | 半组三元组 | `activationSeq` 单独 | 400 `VALIDATION_ERROR` |
| `API-LIVE-09` | 负 offset | `stdoutOffset=-1` | 400 `VALIDATION_ERROR` |
| `API-LIVE-10` | 路径穿越 | `step_id=%2E%2E%5Cx`（URL 编码的 Windows 路径穿越） | 400 `VALIDATION_ERROR`，不发生路径穿越 |
| `API-LIVE-11` | 响应头 | 200 | `Cache-Control: no-store` |
| `API-LIVE-12` | 64 KiB + hasMore | 大文件 | 首次 64 KiB，`hasMore=true`；立即续读不重复 |
| `API-LIVE-13` | 结束竞态 | 查询后删目录 | 重新查询终态后返回 404；仍 running 则 200 空增量 |
| `API-LIVE-14` | 三元组定位 | 多条记录 | 精确返回指定 activation/retry |
| `API-LIVE-15` | 合法 Unicode/空格 ID | `step_id=节点%20A`，记录存在 | 200，正常返回增量（路径组件校验不误杀） |

---

## 5. Playwright UI 测试

| 用例 ID | 场景 | 步骤 | 期望 |
|---|---|---|---|
| `UI-LIVE-01` | 运行中实时追加 | 打开长任务 OP 详情，等待 3s | 输出容器出现 stdout，并持续增长 |
| `UI-LIVE-02` | stderr 标识 | 脚本同时写 stdout/stderr | stderr 有 `[stderr]` 与危险色，同容器展示 |
| `UI-LIVE-03` | 底部跟随 | 保持滚动在底部，等待新输出 | 自动滚到最底部 |
| `UI-LIVE-04` | 上滚不打断 | 手动上滚超过 8px，等待新输出 | `scrollTop` 不变，不强制拉回 |
| `UI-LIVE-05` | 回到底部恢复 | 上滚后再滚到底部，等待新输出 | 恢复自动跟随 |
| `UI-LIVE-06` | 无新数据不刷新 | 暂停输出，观察 DOM | 容器内容与滚动位置不变 |
| `UI-LIVE-07` | 终态 404 回退 | 任务结束 | 停止轮询；状态徽标、耗时、结束时间更新；输出切换为 rawOutput+error |
| `UI-LIVE-08` | 成功但有 stderr | 成功任务写 stderr | 终态同时展示 stdout 与 `[stderr]` |
| `UI-LIVE-09` | 失败/超时 | 失败或超时任务 | 同时展示 `rawOutput` 与 `error`，不只显示 error |
| `UI-LIVE-10` | 历史切换 | 运行中切到另一条记录，再切回 | offset、输出、标签全部重置；不串内容 |
| `UI-LIVE-11` | Workflow 下钻 | 运行中 Workflow 点击节点 | 进入 OP 详情并实时回显 |
| `UI-LIVE-12` | Workflow 返回 | 步骤结束后返回画布 | 节点颜色/状态已更新，无需手动刷新 |
| `UI-LIVE-13` | 生命周期清理 | 返回列表、切换视图、打开另一 OP | 旧定时器停止，无后续请求 |
| `UI-LIVE-14` | 直接刷新详情 | 在 OP 详情刷新页面 | 按 URL 三元组恢复记录，正常实时或终态 |
| `UI-LIVE-15` | waiting 状态 | 打开 waiting 步骤 | 显示“等待执行…”，200 空增量不误报 404 |
| `UI-LIVE-16` | 未执行节点 | 打开无记录节点 | 显示“未执行”，不轮询 |
| `UI-LIVE-17` | 取消终态 | 取消运行中的 OP/Workflow，打开详情 | 显示“已取消”，停止轮询；输出切换为数据库 `rawOutput`/`error`；Workflow 节点状态刷新 |
| `UI-LIVE-18` | reset 上滚保护 | 上滚后触发文件截断/reset，等待新内容 | 不强制拉到底部；回到底部后恢复跟随 |
| `UI-LIVE-19` | 历史切换滚动 | 上滚旧记录后切换到另一条历史 | 按首次打开重建，直接滚到新记录底部 |
| `UI-LIVE-20` | 终态刷新串页保护 | 404 刷新未返回时切换记录，再让旧请求返回 | 旧响应被丢弃，新记录内容不被覆盖 |
| `UI-LIVE-21` | 终态刷新失败提示 | 404 后刷新 Run 失败 | 输出区显示“无法刷新执行结果”，不重启轮询 |
| `UI-LIVE-22` | 400 参数错误提示 | 实时接口返回 400 | 停止轮询，输出区提示参数错误，不再发请求 |
| `UI-LIVE-23` | 离开详情后的终态刷新 | 404 刷新未返回时返回列表，再让旧请求返回 | URL 不被改写，隐藏详情不被旧响应更新 |
| `UI-LIVE-REAL-01` | 真实后端实时链路 | 真实 Python OP 每 0.7s 写 stdout/stderr | 进程结束前页面出现 `real-0/err-0`；终态后回退数据库显示 `real-7` |
| `UI-LIVE-REAL-02` | 真实终态详情 | 真实执行完成后打开详情 | 直接显示数据库输出，无 `[stderr]` 实时标记，状态为成功 |

---

## 6. 包装脚本实时落盘测试

| 用例 ID | 脚本 | 步骤 | 期望 |
|---|---|---|---|
| `WR-BASH-01` | `run.bash` | 循环每 200ms 写 stdout/stderr，运行 5s | 进程未退出时两文件持续增长 |
| `WR-PY-01` | `run.py` | `print` + `sys.stderr.write` 每秒输出 | 文件在进程退出前增长 |
| `WR-PY-02` | `run.py` 子进程 | 用户脚本 `subprocess` 每秒输出 | 子进程输出进入结果文件，不落到包装脚本 stdout |
| `WR-PY-03` | `run.py` 协议隔离 | 声明出参并输出 | `OUTPUT_ARGS:` 只在包装脚本 stdout，不在 stdout_file |
| `WR-PS-01` | `run.ps1` | 每秒 `Write-Output`/`Write-Error -ErrorAction Continue`，运行 5s | 不再 `$so` 整段收集；文件持续增长，3s 内至少 3 行可读 |
| `WR-PS-02` | `run.ps1` 协议隔离 | 声明出参 | `OUTPUT_ARGS:` 只在包装脚本 stdout |
| `WR-PS-03` | `run.ps1` 中文编码 | 输出中文 stdout/stderr | 两文件按 UTF-8 解码正常，无 UTF-16LE 字节 |
| `WR-PROMPT-01` | `run.prompt.ps1` | 假 CLI 每 300ms 输出并 sleep | 执行中 stdout/stderr 两文件均增长；3s 内至少 5 行可读 |
| `WR-PROMPT-02` | `run.prompt.ps1` stdin | stdin 模式大 prompt | 不因写入 stdin 阻塞读取；输出完整 |
| `WR-PROMPT-03` | `run.prompt.bash` | 假 CLI 每秒输出 | 文件持续增长 |
| `WR-CONCURRENT-01` | 写入中并发读（PowerShell） | `run.prompt.ps1`/`run.ps1` 运行 5s，期间每 300ms 打开并读取两文件 | 不出现共享冲突/500，读取到持续增长的内容 |
| `WR-CONCURRENT-02` | 写入中并发读（bash/python） | `run.bash`/`run.py` 运行 5s，期间每 300ms 打开并读取两文件 | 不出现共享冲突，读取到持续增长的内容 |
| `WR-ENV-01` | Python 环境 | 执行 Python 用户脚本 | 继承 `PYTHONUNBUFFERED=1`、`PYTHONIOENCODING=utf-8` |
| `WR-TRUNC-01` | 全部脚本 | 同一结果路径执行两次 | 第二次执行开始即 truncate，不残留第一次内容 |

---

## 7. 回归测试

- 现有 `src/tests/executor.rs`、`src/tests/engine.rs`、`src/tests/api/run.rs` 全部通过。
- 现有 `tests/ui/test_exec.py`、`test_history.py`、`test_runs.py`、`test_workflow.py` 全部通过。
- `client_test` 在成功、失败、超时三种情况下均能清理结果目录。
- `engine` 在成功、失败、超时提前返回、重试前四种路径均清理本次结果目录；`finish_step` 失败时保留现场。
- 包装脚本改造前后，同一脚本 stdout/stderr 内容、UTF-8 编码、单流顺序一致。
- 旧 Run（无结果目录）打开详情不报错，终态输出与现状一致。

---

## 8. 执行方式

```bash
# 快速后端测试
cargo test

# 30s 实时读取重点用例
cargo test ut_live_30s -- --ignored --nocapture --test-threads=1

# UI 集成测试
cd tests/ui
pytest -q
```

---

## 9. 通过标准

1. `UT-LIVE-30S` 通过，且 stdout/stderr 两路都在进程退出前读到前 25 个计数。
2. `UT-*`、`API-LIVE-*`、`WR-*` 全部通过。
3. `UI-LIVE-01` 至 `UI-LIVE-23` 与 `UI-LIVE-REAL-01/02` 全部通过。
4. 回归用例全部通过。
5. 无因实时读取导致的 500 噪声、无路径穿越、无 stdout/stderr 协议污染。
