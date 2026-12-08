# 执行中的任务支持实时回显 —— 任务清单

- 需求目录：`docs/202612/20261207-2346_执行中的任务支持实时回显/`
- 输入基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`
- 执行方式：主会话内按任务编号串行执行，不创建子 Agent、不并行跑任务
- 任务粒度：单个任务可在一轮内完成、可独立验证、可按文件回退

---

## 1. 里程碑

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
|---|---|---|---|
| M1 读取内核 | 建立 offset 读取与结果目录定位 | `live_output.rs`、`executor::result_dir/cleanup`、单元测试 | `UT-OFF-*`、`UT-UTF8-*`、`UT-RESET-*`、路径公式用例通过 |
| M2 生命周期 | 改为先写库后删目录 | executor/engine/client/main 调整 | `finish_step` 后目录仍存在，清理后消失 |
| M3 API | 暴露实时增量接口 | repo 查询、handler、路由 | `API-LIVE-*` 通过 |
| M4 包装脚本 | 输出流式落盘、协议隔离 | 5 个包装脚本 + 执行器环境 | `WR-*` 通过 |
| M5 前端 | 实时轮询、渲染、滚动、回退 | OP/Workflow 详情交互 | `UI-LIVE-*` 通过 |
| M6 集成验收 | 30s 重点用例与全量回归 | 测试结果、文档校验 | `UT-LIVE-30S` 与全量回归通过 |

---

## 2. 任务清单

### M1 读取内核

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T1.1 | 实现 `live_output` 核心读取 | `src/live_output.rs`、`src/tests/live_output.rs`、`src/tests/main.rs` | `StreamChunk`、`read_stream`、UTF-8 边界、64 KiB 截断、reset、Windows 共享读；注册 `mod live_output;` | `design.md`《4.4 增量读取算法》 | `UT-OFF-*`、`UT-UTF8-*`、`UT-RESET-*` 通过；测试模块已注册；并发读不冲突 |
| T1.2 | 暴露结果目录与清理函数 | `src/executor.rs`、`src/tests/executor.rs` | `result_dir`、`cleanup_result_dir`、路径安全校验 | `design.md`《3.2 结果目录与文件路径》《3.3 路径生成 API》 | 正常 ID、`client-test`、非法 ID、Unicode/空格 ID 路径用例通过 |

### M2 生命周期

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T2.1 | 执行器停止自动删除结果目录 | `src/executor.rs` | 仅清理 `.main-*`、`.origin-*`、inner/protocol | `design.md`《5.2 清理责任》 | `execute` 返回后结果目录仍存在 |
| T2.2 | 引擎、Client、启动清理对齐 | `src/engine.rs`、`src/api/client.rs`、`src/main.rs` | `finish_step` 后清理；Client 用完清理；启动残留清理 | `design.md`《5 执行生命周期与清理》 | 正常、重试前、timeout 提前返回均清理；无提前删除 |

### M3 API

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T3.1 | 增加 StepRecord 定位查询 | `src/repo/run.rs` | `step_record_for_output`、`run_exists` | `design.md`《4.3 StepRecord 定位》 | 最新记录/精确三元组用例通过 |
| T3.2 | 实现实时输出 API | `src/api/run.rs`、`src/api/mod.rs` | handler、路由、参数校验、错误映射、`Cache-Control` | `design.md`《4 接口设计》 | 200/400/404、竞态处理正确 |
| T3.3 | 补 API 集成测试 | `src/tests/api/run.rs` | `API-LIVE-01`～`15` | `design.md`《4.6 错误语义》《4.7 结束竞态处理》 | 含路径安全（编码穿越/Unicode 合法值）、64 KiB、结束竞态 |

### M4 包装脚本

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T4.1 | 改造 bash 包装 | `resource/scripts/run.bash`、`run.prompt.bash` | 直接重定向、truncate、允许并发读 | `design.md`《6.2》《6.5》 | 长任务执行中文件持续增长；并发读不冲突 |
| T4.2 | 改造 Python 包装 | `resource/scripts/run.py`、`src/executor.rs` | fd 1/2 重定向、行缓冲、协议隔离、`PYTHONUNBUFFERED=1`、允许并发读 | `design.md`《6.3》《6.7》 | 子进程/协议/长任务/并发读用例通过 |
| T4.3 | 改造 PowerShell 包装 | `resource/scripts/run.ps1` | `ProcessStartInfo` + 双流异步转发、每块 `Write` + `Flush`（或等价异步）、UTF-8、`FileShare.Read`、独立协议文件 | `design.md`《6.4》 | 中文编码、协议隔离、并发读、小流量实时落盘用例通过 |
| T4.4 | 改造 prompt PowerShell 包装 | `resource/scripts/run.prompt.ps1` | 双流异步转发 + 每块 `Write` + `Flush`（或等价异步）、`FileShare.Read`、stdin 处理 | `design.md`《6.6》 | 执行中两文件增长；并发读无共享冲突；无死锁 |
| T4.5 | 补包装脚本用例 | `src/tests/executor.rs`、脚本 fixtures | `WR-*` 用例 | `test-case.md`《6 包装脚本实时落盘测试》 | 5s 长任务、并发读、小流量实时落盘、中文编码与协议隔离通过 |

### M5 前端

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T5.1 | 前端实时状态机 | `resource/ui/index.html` | 会话、递归 timeout、AbortController、生命周期 | `design.md`《7.1》《7.3》《7.8》 | 无请求堆积；离开即停止 |
| T5.2 | 增量渲染与滚动 | `resource/ui/index.html` | stdout/stderr 合并、`[stderr]`、8px 跟随 | `design.md`《7.4》《7.5》 | `UI-LIVE-01`～`06` 通过 |
| T5.3 | 终态回退与 Workflow 联动 | `resource/ui/index.html`、`api.js` | 404 刷新、数据库输出、画布后台刷新 | `design.md`《7.6》《7.7》 | `UI-LIVE-07`～`12` 通过 |
| T5.4 | 补 Playwright UI 用例 | `tests/ui/test_exec.py` 或新文件 | `UI-LIVE-01`～`23` 与 `UI-LIVE-REAL-01/02` | `test-case.md`《5 Playwright UI 测试》 | 全部通过 |

### M6 集成验收

| 编号 | 任务 | 涉及模块/文件 | 产出物 | 对应设计 | 完成判据 |
|---|---|---|---|---|---|
| T6.1 | 落地 30s 重点用例 | `src/tests/live_output.rs` | `UT-LIVE-30S` | `test-case.md`《3.1 重点用例》 | 3s 内两路首计数可见；每个计数不晚于计划时间 +2s，退出前各 ≥25、最终各 30 |
| T6.2 | 全量回归与文档校验 | 全仓库、需求文档 | 测试结果、文档校验记录；无问题时删除 `validation.md` | 全部设计章节 | 回归通过；文档追溯无断点 |

---

## 3. 实现顺序与依赖

```text
T1.1 → T1.2 → T2.1 → T2.2 → T3.1 → T3.2 → T3.3 → T5.1 → T5.2 → T5.3 → T5.4
  │
  └→ T4.1 → T4.2 → T4.3 → T4.4 → T4.5 → T6.1
T5.4 ───────────────────────────────────────────────→ T6.2
T6.1 ───────────────────────────────────────────────→ T6.2
```

- 关键路径：`T1.1 → T1.2 → T2.1 → T2.2 → T3.1 → T3.2 → T5.1 → T5.2 → T5.3 → T5.4 → T6.2`；`T6.1` 在 `T4.5` 后执行，与前端任务没有代码依赖。
- `T4.*` 依赖 `T1.1/T1.2`，可与 `T3.*`、`T5.*` 逻辑并行，但本流程按编号串行执行。
- `T5.*` 依赖 `T3.2` 的真实接口契约。
- `T6.1` 依赖 `T4.5`；`T6.2` 依赖 `T5.4` 与 `T6.1`。
- 所有任务按编号串行推进；图中的分叉只表示逻辑依赖，不表示并行执行。

---

## 4. 完成判据与验证命令

| 阶段 | 验证方式 | 通过标准 |
|---|---|---|
| M1 | `cargo test live_output`、路径单测 | 读取/UTF-8/reset/路径公式通过 |
| M2 | `cargo test engine`、`cargo test executor` | 清理顺序与 Client 清理通过 |
| M3 | `cargo test api::run` | API-LIVE 全通过 |
| M4 | 包装脚本长任务测试 | 进程未退出时文件持续增长 |
| M5 | `cd tests/ui && pytest -q` | UI-LIVE 全通过 |
| M6 | `cargo test` + 30s 用例 + UI 回归 | 全量通过，无新增失败 |

30s 重点用例：

```bash
cargo test ut_live_30s -- --ignored --nocapture --test-threads=1
```

---

## 5. 追溯关系

| 需求/设计 | 任务 |
|---|---|
| `proposal.md`《4.1 实时输出接口》 | T1.1、T1.2、T3.1、T3.2、T3.3 |
| `proposal.md`《4.1.4 增量读取规则》 | T1.1、T3.3 |
| `proposal.md`《4.1.3 HTTP 状态语义》 | T3.2、T3.3 |
| `proposal.md`《4.2 执行生命周期调整》 | T2.1、T2.2 |
| `proposal.md`《4.2.4 包装脚本实时落盘》 | T4.1、T4.2、T4.3、T4.4、T4.5 |
| `proposal.md`《4.3 OP 执行详情》 | T5.1、T5.2、T5.3、T5.4 |
| `proposal.md`《4.4 Workflow 执行详情》 | T5.3、T5.4 |
| `design.md`《3.2 结果目录与文件路径》 | T1.2、T3.2 |
| `design.md`《4.4 增量读取算法》 | T1.1、T3.3 |
| `design.md`《5 执行生命周期与清理》 | T2.1、T2.2 |
| `design.md`《6 包装脚本改造》 | T4.1～T4.5 |
| `design.md`《7 前端设计》 | T5.1～T5.4 |
| `use-case.md` UC-01/UC-02/UC-06 | T5.1、T5.2、T5.4 |
| `use-case.md` UC-03/UC-08 | T2.2、T5.3、T5.4 |
| `use-case.md` UC-04/UC-05/UC-07 | T5.3、T5.4 |
| `test-case.md`《3.1 重点用例》 | T6.1 |

---

## 6. 风险、回退与范围排除

### 6.1 风险与应对

| 风险 | 应对 |
|---|---|
| PowerShell 协议隔离失败 | 独立协议文件 + `WR-PS-02` 专项用例 |
| PowerShell 输出编码变成 UTF-16LE | `ProcessStartInfo` + UTF-8 输出编码 + `WR-PS-03` |
| Windows 文件共享冲突导致读取 500 | 写入端 `FileShare.Read`、读取端共享读写删 + `WR-CONCURRENT-01` |
| Python fd 重定向导致子进程输出丢失 | `dup2` + 保存原始 stdout + `WR-PY-02` |
| prompt CLI 自身块缓冲 | 记录为外部风险，不以 PTY 扩大范围 |
| 大输出导致 UI 卡顿 | 64 KiB 分片 + 现有滚动容器，不引入虚拟滚动 |
| `finish_step` 写库失败 | 保留目录，依赖现有恢复/终止机制 |

### 6.2 回退检查点

- M1：回退 `live_output.rs`、`executor` 路径函数与测试。
- M2：回退 `executor/engine/client/main` 清理改动。
- M3：回退 `api/run.rs` 路由与 handler、repo 查询。
- M4：回退对应 `resource/scripts/*`，重新发布资源。
- M5：回退 `index.html` 轮询代码。
- 无数据库迁移，不需要数据回滚。

### 6.3 范围排除

- 不做 WebSocket/SSE。
- 不新增数据库字段或原始 prompt stdout 持久化。
- 不引入 PTY/`stdbuf`。
- 不做虚拟滚动、跨标签页轮询合并。
- 不改变现有执行器入参/出参协议。
- 不在 Workflow 画布节点上直接展示输出。
