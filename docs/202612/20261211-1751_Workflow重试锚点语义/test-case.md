# Workflow 重试锚点语义 —— 测试用例

## 1. 测试策略

| 层次 | 目标 | 入口 |
| --- | --- | --- |
| 单元测试 | 锚点计算、排序、去重、范围、资格判断 | `cargo test`，`src/tests/retry.rs` |
| 仓储测试 | 锚点表、事务、批量查询、迁移、级联删除 | `cargo test`，`src/tests/repo/run.rs` |
| API 测试 | 列表/详情/`can-retry`/`retry` 契约 | 现有 API 测试 harness |
| UI 测试 | 列表、弹窗、画布、按钮状态 | `pytest tests/ui/...` |
| 集成回归 | 真实 Workflow 执行、取消、终止、重试 | `tests/fixtures` + UI/CLI |

执行环境：

- 本机 Windows。
- 后端：`D:\cargo_target\debug\ai-automation.exe`。
- Python：`C:\develop\Python312\python.exe`。
- 前端静态资源：`resource/ui/`，无需构建。

## 2. 测试数据

| 数据 | 用途 |
| --- | --- |
| `tests/fixtures/tc_x3/wf_tc_fail.zip` | 三节点失败 Workflow，现有重试回归 |
| `retry_demo_3nodes` | `step1_ok → step2_fail → step3_tail`，手工重试 |
| `wf_retry_caught.zip`（新增） | `B` 失败走 `D`，`D` 成功结束 |
| `wf_retry_success_deadend.zip`（新增） | `B` 成功但无出边、无 End |
| `wf_retry_parallel_fail.zip`（新增） | 并行 `B`、`C` 均无失败出边 |
| `wf_retry_graceful.zip`（新增） | `A → B → C → D`，B 运行中取消 |
| `wf_retry_graceful_join.zip`（新增） | `B → D`、`C → D` 汇合，取消时 B、C 运行中 |
| `wf_retry_force.zip`（新增） | `A → B → C`，B 运行中强制终止 |
| `wf_retry_timeout.zip`（新增） | `B` 超时，分别有无失败出边 |

## 3. 单元测试

### UT-RETRY-001 失败被失败分支接住，不产生锚点

- 前置：`A → B`，`B` 成功走 `C`、失败走 `D`；`B` 最新记录 `failed`，`D` 最新记录 `success`，Run `success`。
- 步骤：调用 `anchors_for_terminal(conn, run_id, "success", &[])`。
- 预期：锚点为空；`B` 不在结果中。

### UT-RETRY-002 失败且无失败出边，自身为锚点

- 前置：`A → B`，`B` 无失败出边，`B` 最新 `failed`，Run `failed`。
- 步骤：调用 `anchors_for_terminal(..., "failed", &[])`。
- 预期：1 个锚点 `B`，`reason=failed_no_outgoing`，`status=failed`，`synthetic=false`。

### UT-RETRY-003 成功死路，自身为锚点

- 前置：`A → B`，`B` 无成功出边、无 End，`B` 最新 `success`，Run `failed`。
- 步骤：调用 `anchors_for_terminal(..., "failed", &[])`。
- 预期：1 个锚点 `B`，`status=success`，`reason=success_no_outgoing`。

### UT-RETRY-004 超时被失败出边接住，不产生锚点

- 前置：`B` 最新 `timeout`，失败出边到 `D`，`D` 最新 `success`，Run `success`。
- 步骤：调用 `anchors_for_terminal(..., "success", &[])`。
- 预期：锚点为空。

### UT-RETRY-005 超时无失败出边，自身为锚点

- 前置：`B` 最新 `timeout`，无失败出边，Run `failed`。
- 步骤：调用 `anchors_for_terminal(..., "failed", &[])`。
- 预期：1 个锚点 `B`，`reason=timeout_no_outgoing`。

### UT-RETRY-006 强制终止运行中节点为锚点

- 前置：`A` success，`B` 最新 `cancelled`，Run `cancelled`，`cancel_mode=force`。
- 步骤：调用 `anchors_for_terminal(..., "cancelled", &[])`，或 `anchors_for_force(..., ["B"])`。
- 预期：`B` 为锚点，`reason=cancelled_running`，`status=cancelled`。

### UT-RETRY-007 普通取消直接后继为合成锚点

- 前置：`B` 最新 `success`，`cancel_requested=1`；`C` 无记录；`cancel_frontier=[]`；Run `cancelled`，`cancel_mode=graceful`。
- 步骤：调用 `anchors_for_terminal(..., "cancelled", &[])`。
- 预期：1 个锚点 `C`，`synthetic=true`，`status=cancelled`，`reason=cancelled_successor`；`B` 不是锚点。

### UT-RETRY-008 普通取消多直接后继去重

- 前置：`B`、`C` 均 `success`、`cancel_requested=1`，二者成功出边都指向 `D`；`D` 无记录。
- 步骤：调用 `anchors_for_terminal(..., "cancelled", &[])`。
- 预期：只有 1 个锚点 `D`，不重复。

### UT-RETRY-009 普通取消中运行节点失败且无失败出边

- 前置：`B` 最新 `failed`、`cancel_requested=1`，无失败出边。
- 步骤：调用 `anchors_for_terminal(..., "cancelled", &[])`。
- 预期：`B` 为锚点，`reason=failed_no_outgoing`，不是 `C`。

### UT-RETRY-010 普通取消前沿节点为合成锚点

- 前置：`cancel_frontier=["C"]`，`C` 无记录，Run `cancelled`。
- 步骤：调用 `anchors_for_terminal(..., "cancelled", &["C".into()])`。
- 预期：`C` 为 `cancelled_successor` 合成锚点。

### UT-RETRY-011 下游 BFS 范围

- 前置：`B → C → D`，`B` 为锚点，另有无关分支 `E → F`。
- 步骤：调用 `downstream_scope`。
- 预期：集合包含 `B`、`C`、`D`，不包含 `E`、`F`；不含 Start/End 派发节点。

### UT-RETRY-012 可重试资格矩阵

- 前置：构造不同状态 Run / wf / job / anchors。
- 步骤：逐项调用 `can_retry`。
- 预期：
  - `success` -> false；
  - `timeout` -> false；
  - `waiting/running/terminating` -> false；
  - `failed` + 空锚点 -> false；
  - `cancelled` + 非空锚点 -> true；
  - `target=op` -> false；
  - 版本不一致 / needsUpdate -> false。

### UT-RETRY-013 `retry_from_step_ids` 兼容解析

- 前置：Run 只有 `retryFromStepId="B"`；另一 Run 有 `retryFromStepIds=["B","C"]`。
- 步骤：调用 `parse_retry_step_ids`。
- 预期：旧值返回 `["B"]`；新值返回 `["B","C"]`；都为空返回 `[]`。

### UT-RETRY-014 锚点排序与去重

- 前置：同一 step 同时命中 `cancelled_running` 和 `failed_no_outgoing`；Workflow 节点顺序为 `B`、`C`。
- 步骤：调用锚点计算。
- 预期：保留 `cancelled_running`；按 `B`、`C` 的 `sort_order` 排序；无重复 stepId。

### UT-RETRY-015 合成锚点元数据兜底

- 前置：普通取消直接后继 `C` 无 step 记录；Workflow 节点 `C` 配置 `opId="op_c"`、`opVersion=2`、`label="抓取数据"`；分别构造当前 OP 定义存在、OP 已删除、`opId` 缺失、`label` 缺失四种情况。
- 步骤：调用普通取消锚点计算，检查合成锚点的 `op_id`、`op_version`、`op_name`、`synthetic`、`reason`。
- 预期：
  - OP 定义存在时 `op_name` 取 OP 名称；
  - OP 已删除时 `op_name` 取 `label`；
  - `opId` 缺失时 `op_id` 退回 `step_id`；
  - `label` 也缺失时 `op_name` 退回 `step_id`；
  - `synthetic=1`、`reason=cancelled_successor`，且不因 OP 缺失阻断锚点生成。

## 4. 仓储测试

### RT-001 新建库包含锚点表与新列

- 步骤：用 `schema.sql` 建库，查询 `sqlite_master` 与 `PRAGMA table_info`。
- 预期：
  - `run_retry_anchors` 存在；
  - `job_runs.cancel_mode`、`job_runs.retry_from_step_ids` 存在；
  - `step_records.cancel_requested` 存在。

### RT-002 存量库迁移幂等

- 步骤：构造缺列旧库，连续执行两次 `ensure_column`。
- 预期：列补一次，第二次不报错；旧数据保留；默认值正确。

### RT-003 锚点替换与读取

- 步骤：写入 2 个锚点，读取；再替换为 1 个锚点。
- 预期：第一次返回 2 个且顺序正确；第二次只返回 1 个；无残留。

### RT-004 `finalize_run` 事务写入锚点

- 前置：Run `running`，有 waiting step。
- 步骤：调用 `finalize_run(..., "failed", ..., Some("graceful"), anchors)`。
- 预期：
  - Run `failed`；
  - waiting step 变 `cancelled`；
  - 锚点表写入成功；
  - 事务失败时三者都不变。

### RT-005 `cancel_run_immediately` 写 `cancel_mode` 与锚点

- 前置：Run `running`，有 running step。
- 步骤：调用 `cancel_run_immediately(..., "force", anchors)`。
- 预期：Run `cancelled`、`cancel_mode=force`、running step `cancelled`、锚点写入。

### RT-006 批量锚点查询

- 前置：3 个 Run，其中 2 个有锚点。
- 步骤：`retry_anchors_by_run_ids`。
- 预期：返回 map 包含 3 个 key；无锚点的 Run 为空数组；顺序按 `sort_order`。

### RT-007 `retry_from_step_ids` 读写

- 步骤：更新 Run 的 `retry_from_step_ids='["B","C"]'`，读取 `run_json`。
- 预期：`retryFromStepIds` 为数组；`retryFromStepId` 仍为 `B`；旧字段为空时能回退。

### RT-008 `cancel_requested` 标记

- 前置：Run 有 `running`、`success`、`waiting` 三种 step。
- 步骤：调用 `mark_cancel_requested`。
- 预期：只有 `running` 记录为 1；其他为 0；重复调用幂等。

### RT-009 锚点级联删除

- 步骤：写入 Run + 锚点，删除 Run。
- 预期：`run_retry_anchors` 对应该 Run 的记录全部删除。

### RT-010 锚点表约束

- 步骤：插入重复 `(run_id, step_id)`；插入非法 `status` / `reason`。
- 预期：重复主键失败；非法枚举被 CHECK 拒绝；`synthetic` 默认 0。

### RT-011 超期清理删除锚点

- 前置：两个终态 Run，其中一个超期，均写锚点。
- 步骤：`cleanup_history(conn, 100, 100, 180, now)`。
- 预期：超期 Run 的 `job_runs` 与 `run_retry_anchors` 均删除；未超期 Run 的锚点保留。

### RT-012 单 Job 超量清理删除锚点

- 前置：同一 Job 3 个终态 Run，`max_per_job=2`，均写锚点。
- 步骤：`cleanup_history(conn, 2, 100, 180, now)`。
- 预期：最旧 Run 的 `job_runs` 与锚点删除；最新 2 个 Run 的锚点保留。

### RT-013 总量超量清理删除锚点

- 前置：多个 Job 共 5 个终态 Run，`max_total=2`，均写锚点。
- 步骤：`cleanup_history(conn, 100, 2, 180, now)`。
- 预期：仅保留最新 2 个 Run；其余 Run 与锚点全部删除；无孤儿。

### RT-014 启动孤儿锚点清理

- 前置：手工插入一条 `run_id` 不存在的锚点。
- 步骤：执行启动孤儿清理 SQL。
- 预期：孤儿锚点删除；正常 Run 的锚点保留。

### RT-015 在途 Run 不清理锚点

- 前置：`running` Run 有锚点（异常数据），`success` Run 有锚点。
- 步骤：`cleanup_history`。
- 预期：`running` Run 及其锚点保留；`success` Run 按策略处理。

## 5. API 测试

### API-001 列表返回锚点与 canRetry

- 前置：3 个 Run：success、failed 单锚点、cancelled 多锚点。
- 步骤：`GET /api/runs`。
- 预期：
  - success：`retryAnchors=[]`、`canRetry=false`；
  - failed：`retryAnchors` 1 个、`retryStepIds` 1 个、`canRetry=true`；
  - cancelled：多锚点、`canRetry=true`；
  - 每项都有 `failedStep` 兼容字段。

### API-002 详情返回锚点与 step 标记

- 步骤：`GET /api/runs/{failedRunId}`。
- 预期：
  - `retryAnchors`、`retryStepIds`、`canRetry` 存在；
  - 锚点 step 的 `isRetryAnchor=true`、`retryAnchorReason` 正确；
  - 非锚点 step 为 false / null。

### API-003 `can-retry` 状态矩阵

- 步骤：对 success、failed 有锚点、failed 空锚点、cancelled 有锚点、timeout、running 分别请求。
- 预期：
  - success false；
  - failed 有锚点 true；
  - failed 空锚点 false，reason “没有可重试的阻塞节点。”；
  - cancelled 有锚点 true；
  - timeout false；
  - running false。

### API-004 多锚点重试创建新 Run

- 前置：failed Run 有 2 个锚点 `B`、`C`。
- 步骤：`POST /api/runs/{id}/retry`。
- 预期：
  - 返回新 `runId`；
  - 新 Run `retryFromRunId=原 Run`；
  - `retryFromStepIds=["B","C"]`；
  - 原 Run 状态不变。

### API-005 空锚点重试被拒绝

- 前置：failed Run，锚点为空。
- 步骤：`POST /retry`。
- 预期：409 `RETRY_NOT_ALLOWED`；不创建新 Run；原 Run 不变。

### API-006 客户端传入锚点被忽略

- 步骤：`POST /retry` body 传 `{"retryStepIds":["伪造"]}`。
- 预期：服务端按自身锚点创建；新 Run 的 `retryFromStepIds` 不含“伪造”。

### API-007 复制 success 排除锚点及下游

- 前置：旧 Run 有 success `A`、success `B`（锚点下游）、failed `C`（锚点）、success `D`（无关分支）。
- 步骤：重试后读取新 Run steps。
- 预期：
  - 新 Run 含 `A`、`D` 的 success 记录；
  - 不含 `B`、`C` 的旧记录；
  - 锚点 `C` 在新 Run 中重新执行。

### API-008 重试复制失败清理新 Run

- 前置：mock `copy_success_steps` 返回错误。
- 步骤：`POST /retry`。
- 预期：返回 500；新 Run 为 `cancelled`；不 spawn；原 Run 不变。

### API-009 普通取消写入合成锚点

- 前置：`A → B → C`，B 运行中，普通取消。
- 步骤：取消后读取详情。
- 预期：B `success`；C 锚点 `cancelled_successor`；`canRetry=true`；D 未记录、非锚点。

### API-010 强制终止写入运行中锚点

- 前置：`A → B → C`，B 运行中，强制终止。
- 步骤：终止后读取详情。
- 预期：B `cancelled`、锚点 `cancelled_running`；C 未记录、非锚点；`canRetry=true`。

### API-011 成功 Run 不可重试

- 前置：Run `success`，中间有 failed step。
- 步骤：`GET /can-retry`、`POST /retry`。
- 预期：`canRetry=false`；POST 409；不创建新 Run。

### API-012 版本不一致不可重试

- 前置：Run 的 `workflowVersion` 与当前 Workflow 不一致。
- 步骤：`GET /can-retry`。
- 预期：false，reason 包含“版本已更新”。

## 6. UI 测试

### UI-001 重试弹窗列出多锚点

- 前置：打开一个 2 锚点的 failed Run。
- 步骤：点击“重试”。
- 预期：
  - 标题“重试: …”；
  - 文案“将从以下 2 个节点开始重试”；
  - 两行锚点，含节点名、状态、原因；
  - 不再显示固定单选“从失败节点开始重试”；
  - 版本使用选项保留。

### UI-002 成功死路文案

- 前置：成功死路 Run。
- 步骤：打开重试弹窗。
- 预期：锚点显示“成功但无后续”，不显示“失败”；状态徽标不是 failed。

### UI-003 列表失败节点列

- 前置：单锚点、双锚点、四锚点 Run 各一个。
- 步骤：打开运行历史。
- 预期：
  - 单锚点显示节点名；
  - 双锚点显示 `A、B`；
  - 四锚点显示 `A、B 等 4 个`；
  - 无锚点显示 `-`。

### UI-004 重试按钮状态

- 前置：success、failed 有锚点、failed 空锚点、timeout、running。
- 步骤：查看列表和详情。
- 预期：
  - success 不显示重试；
  - failed 有锚点显示可用；
  - failed 空锚点禁用，title 含“没有可重试的阻塞节点”；
  - timeout 禁用；
  - running 不显示重试。

### UI-005 普通取消画布

- 前置：`A → B → C → D`，B 运行中普通取消，B 成功。
- 步骤：打开执行详情。
- 预期：
  - B 成功；
  - C 显示“已取消 · 重试起点”；
  - D 显示“未执行”；
  - C 不可点击进入详情；
  - 顶部文案“执行已取消。重试起点: C”。

### UI-006 强制终止画布

- 前置：`A → B → C`，B 运行中强制终止。
- 步骤：打开执行详情。
- 预期：
  - B 显示“已取消 · 重试起点”；
  - C 显示“未执行”；
  - 顶部文案“执行已取消。重试起点: B”。

### UI-007 成功死路画布

- 前置：成功死路 Run。
- 步骤：打开执行详情。
- 预期：
  - 节点仍显示“成功”；
  - 同时有“重试起点”标记；
  - 顶部“执行失败。重试起点: B”；
  - 不显示“失败”。

### UI-008 多锚点重试后新 Run

- 前置：双锚点 failed Run。
- 步骤：重试，等待新 Run 完成，打开新 Run 详情。
- 预期：
  - 新 Run 的 `retryFromStepIds` 有 2 个；
  - 画布同时显示两个重试起点重新执行；
  - 非锚点成功前驱显示为已复制成功；
  - 汇合节点正常到达。

### UI-009 旧 Run 无锚点

- 前置：升级前已存在的 failed Run，锚点表为空。
- 步骤：打开列表/详情。
- 预期：
  - `canRetry=false`；
  - 重试禁用；
  - 重跑可用；
  - 不崩溃。

### UI-010 锚点名转义

- 前置：锚点 opName 含 `<script>` 类似字符。
- 步骤：打开弹窗/列表。
- 预期：按文本转义显示，不执行脚本。

## 7. 集成与回归

### IT-001 三节点失败重试

- 数据：`retry_demo_3nodes`（`step1_ok → step2_fail → step3_tail`）。
- 步骤：执行 -> 失败 -> 重试 -> 查看新 Run。
- 预期：
  - 原 Run `failed`；
  - 新 Run `failed`；
  - 新 Run 含 `step1_ok success`、`step2_fail failed`；
  - `retryFromStepIds=["step2_fail"]`；
  - `step3_tail` 未执行；
  - 现有 `test_x5e_retry` 断言更新后通过。

### IT-002 失败被失败分支接住

- 数据：`wf_retry_caught.zip`。
- 步骤：执行 -> 失败走 D -> 成功。
- 预期：Run `success`；`B` 不是锚点；无重试按钮；`test_x5e_retry` 的“成功不可重试”分支通过。

### IT-003 并行双失败

- 数据：`wf_retry_parallel_fail.zip`。
- 步骤：并行 B、C 均失败 -> Run failed -> 重试。
- 预期：锚点 2 个；弹窗 2 行；新 Run 同时执行 B、C；不串行。

### IT-004 普通取消

- 数据：`wf_retry_graceful.zip`。
- 步骤：B 运行中普通取消 -> B 完成 -> 查看锚点 -> 重试。
- 预期：C 为 cancelled 合成锚点；D 未开始；重试从 C 开始；B 成功记录复制。

### IT-005 普通取消汇合

- 数据：`wf_retry_graceful_join.zip`。
- 步骤：B、C 运行中取消 -> 均成功 -> 重试。
- 预期：D 为唯一锚点；重试后 D 正常触发；无重复锚点。

### IT-006 强制终止

- 数据：`wf_retry_force.zip`。
- 步骤：B 运行中强制终止 -> 查看锚点 -> 重试。
- 预期：B 为 `cancelled_running` 锚点；C 未开始；重试从 B 开始。

### IT-007 节点超时

- 数据：`wf_retry_timeout.zip`。
- 步骤：Workflow 内的 op 节点分别执行“无失败出边”“有失败出边”两个变体；另执行一个独立 OP Run 超时回归。
- 预期：
  - 无失败出边：Run failed，B 为 timeout 锚点；
  - 有失败出边：Run success，B 不是锚点；
  - 新执行不出现 Workflow `status=timeout`；
  - 独立 OP Run 仍按原行为收敛 `timeout`，不受 Workflow 节点超时改动影响。

### IT-008 重跑回归

- 前置：success / failed / cancelled / timeout 终态 Run。
- 步骤：逐个点击“重跑”。
- 预期：重跑逻辑不变；不依赖锚点；从 Start 全量执行。

### IT-009 OP 重试/重跑回归

- 前置：OP Run。
- 步骤：执行 OP 失败 -> 重试/重跑。
- 预期：OP 语义不变；`canRetry=false`（仅 Workflow 支持重试）；重跑可用；OP 超时仍可落 `timeout`。

### IT-010 旧数据兼容

- 前置：升级前数据库，含旧 failed/cancelled/timeout Run。
- 步骤：启动新版本，打开列表/详情。
- 预期：
  - 迁移成功；
  - 旧 Run 锚点为空、`canRetry=false`；
  - 旧 timeout 状态保留；
  - 不自动改写历史。

### IT-011 历史清理联动

- 前置：配置较小的保存时长 / 单 Job 条数 / 总量，制造带锚点的终态 Run。
- 步骤：触发清理任务，检查 `job_runs` 与 `run_retry_anchors`。
- 预期：
  - 超期、单 Job 超量、总量超量三种路径都删除对应锚点；
  - 无 `run_id` 指向已删除 Run 的孤儿锚点；
  - 保留 Run 的锚点与重试资格不受影响；
  - 重启后孤儿清理不报错。

## 8. 验收标准追溯

| 验收标准 | 测试用例 |
| --- | --- |
| 1. 最终 success 不可重试 | UT-RETRY-001、API-011、IT-002 |
| 2. B 失败走 D，D 成功，B 不是锚点 | UT-RETRY-001、IT-002 |
| 3. B 失败无失败出边 | UT-RETRY-002、API-004、IT-001 |
| 4. 成功死路 | UT-RETRY-003、UI-002、UI-007 |
| 5. 超时无失败出边 | UT-RETRY-005、IT-007 |
| 6. 超时有失败出边 | UT-RETRY-004、IT-007 |
| 7. 并行一个失败、其他运行 | UT-RETRY-002、IT-003 |
| 8. 并行多失败全部重试 | UT-RETRY-008、IT-003、UI-008 |
| 9. 普通取消单节点 | UT-RETRY-007、UT-RETRY-015、API-009、UI-005 |
| 10. 普通取消多节点/汇合 | UT-RETRY-008、UT-RETRY-015、IT-005 |
| 11. 强制终止单节点 | UT-RETRY-006、API-010、UI-006 |
| 12. 强制终止 + 既有失败节点 | UT-RETRY-006、API-010 |
| 13. 空锚点不可重试 | UT-RETRY-012、API-005、UI-004 |
| 14. 非终态不可重试 | UT-RETRY-012、API-003 |
| 15. 新 Run 多 retry_step_ids | API-004、IT-001 |
| 16. 复制 success 排除锚点及下游 | API-007、UT-RETRY-011、IT-004 |
| 17. 列表/详情多锚点展示 | API-001、API-002、UI-001、UI-003 |
| 18. 新执行无 Workflow timeout | UT-RETRY-005、IT-007 |
| 19. 存量回归 | IT-001、IT-004、IT-005、IT-006、IT-008、IT-009、IT-010 |
| 20. 超期/超量清理锚点，启动清理孤儿 | RT-011~015、IT-011 |

## 9. 不在本次测试范围

- 全局 DAG 死锁检测：锚点按单节点出边判定，不求解全局可调度性；无节点致因的空锚点按“不可重试”处理。
- 跨机器重试。
- 前端构建链、浏览器兼容性矩阵（仅现有 Chromium 内核）。
- 性能压测：仅验证 100 节点 Workflow 的锚点计算与列表批量查询不出现明显卡顿。

## 10. 补充（2026-12-14）：列表页重试入口（懒加载适配）

- [新增] UI-005（代码用例 `tests/ui/test_runs.py::test_tc_r4_retry_and_rerun_from_list`）：运行历史列表页直接点「重试」——真实执行失败 Workflow（无 failure 出边，产生 `failed_no_outgoing` 锚点）后进列表，行内「重试」按钮可点，弹窗出现且「重试起点」列表非空；点击链路无「Run 不存在」类 alert。
- [新增] UI-006（同用例后半段）：列表页点成功 OP run 的「重跑」——重跑弹窗出现，无「不可重跑」误报。
- [新增] 回归口径：`test_runs.py` 全文件 7/7 通过；`test_history.py + test_exec.py` 24/24 通过。
- 待确认：无。
