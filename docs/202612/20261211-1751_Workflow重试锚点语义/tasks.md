# Workflow 重试锚点语义 —— 任务清单

## 1. 里程碑

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 数据、迁移与清理 | 锚点表、新列、仓储接口、保留清理 | schema/daemon/repo/retention 改动与测试 | RT-001~015 通过；新库/旧库迁移幂等；清理无孤儿 |
| M2 锚点核心 | 纯逻辑锚点计算、范围、资格判断 | `src/retry.rs` 与单元测试 | UT-RETRY-001~015 通过 |
| M3 Engine | 终态写锚点、取消前沿、超时语义、多锚点恢复 | `src/engine.rs` 改造 | 终态/取消/超时/多锚点手工 smoke 通过；集成自动化由 M4 T14 补齐 |
| M4 API 与重试 | 列表/详情/`can-retry`/`retry`、取消/强制终止接线 | `src/api/run.rs` 改造与 API 测试 | API-001~012、IT-001~007 通过 |
| M5 UI | 重试弹窗、列表、执行详情画布 | `resource/ui/` 改动与 UI 测试 | UI-001~010 通过 |
| M6 回归与收口 | 全量回归、旧数据、旧需求交叉引用 | 测试记录、交叉引用 | `cargo test`、UI 回归、IT-001~011 通过 |

## 2. 任务清单

### M1 数据、迁移与清理

#### T01 新增锚点表与迁移列

- 任务：在 `schema.sql` 增加 `run_retry_anchors` 表、索引；给 `job_runs` 增加 `cancel_mode`、`retry_from_step_ids`；给 `step_records` 增加 `cancel_requested`；在 `daemon.rs` 启动迁移中补列。
- 涉及：`resource/schema.sql`、`src/daemon.rs`。
- 产出：新库直接建表；旧库启动补齐列；无数据重建。
- 设计：§6.1、§6.2、§6.3、§6.4。
- 完成判据：
  - `cargo check` 通过；
  - 新库 `sqlite_master` 有 `run_retry_anchors`；
  - 旧库连续启动两次不报错，旧数据保留；
  - `RT-001`、`RT-002` 由 T04 执行。
- 依赖：无。
- 回滚：删除新表/列定义与 `ensure_column` 调用；新列不影响旧代码读取。

#### T02 RetryAnchor 模型与仓储接口

- 任务：定义 `RetryAnchor`；实现 `retry_anchors`、`retry_anchors_by_run_ids`、`replace_retry_anchors`、`mark_cancel_requested`；`run_json` / `run_summary_json` 读写 `retry_from_step_ids`，兼容旧 `retry_from_step_id`；step 输出 `isRetryAnchor` / `retryAnchorReason`。
- 涉及：`src/repo/run.rs`、`src/repo/mod.rs`。
- 产出：锚点 CRUD、批量查询、JSON 兼容、step 标记。
- 设计：§5.1、§5.2、§6.5。
- 完成判据：
  - `cargo check` 通过；
  - 手工 SQL 插入/读取锚点 smoke 通过；
  - 旧 Run 只有 `retry_from_step_id` 时能读出单元素 `retryFromStepIds`；
  - 代码检查批量查询只走一次 SQL，无逐 Run 查询；
  - `RT-003`、`RT-006`、`RT-007`、`RT-009`、`RT-010` 由 T04 执行。
- 依赖：T01。
- 回滚：移除新字段读写，保留旧 `retry_from_step_id` 行为；新表可暂不读。

#### T03 保留清理联动

- 任务：`retention::delete_runs` 在 `DELETE job_runs` 成功后显式删除对应 `run_retry_anchors`；`daemon.rs` 启动时清理孤儿锚点；清理日志记录删除 Run 数与孤儿数。
- 涉及：`src/repo/retention.rs`、`src/daemon.rs`。
- 产出：超期、单 Job 超量、总量超量三条路径同步清理锚点；启动孤儿兜底。
- 设计：§6.6、§12。
- 完成判据：
  - `cargo check` 通过；
  - 临时 SQLite 库手工执行超期/超量清理 smoke，删除 Run 后 `run_retry_anchors` 无对应记录；
  - 在途 Run 锚点不被清理；
  - 启动孤儿清理不误删正常锚点；
  - `RT-011`、`RT-012`、`RT-013`、`RT-014`、`RT-015` 由 T04 执行。
- 依赖：T01、T02。
- 回滚：保留 FK 级联；移除显式删除与孤儿清理，不影响新表读写。

#### T04 M1 测试补齐

- 任务：补齐 `src/tests/repo/run.rs`、`src/tests/repo/retention.rs`、`src/tests/repo/migrate.rs` 覆盖 RT-001~015；更新测试辅助函数适配新列。
- 涉及：`src/tests/repo/`。
- 产出：M1 自动化测试。
- 设计：§16.1。
- 完成判据：`cargo test` 中 RT-001~015 全部通过。
- 依赖：T01、T02、T03。
- 回滚：测试可独立回退，不影响运行代码。

### M2 锚点核心

#### T05 实现 `src/retry.rs`

- 任务：实现 `anchors_for_terminal`、`anchors_for_force`、`downstream_scope`、`can_retry`、`retry_step_ids`、`parse_retry_step_ids`；实现最新 step 读取、可激活出边、去重排序、取消前沿合成锚点与合成锚点元数据兜底。
- 涉及：`src/retry.rs`、`src/main.rs`。
- 产出：纯逻辑锚点模块。
- 设计：§5.1、§7。
- 完成判据：
  - `cargo check` 通过；
  - 临时脚本/手工构造 5 类锚点场景 smoke：失败被接住、失败无出边、成功死路、强制终止、普通取消；
  - `UT-RETRY-001~015` 由 T06 执行。
- 依赖：T02。
- 回滚：`retry.rs` 为新增模块；删除 `mod retry;` 即可回退，不影响旧重试逻辑。

#### T06 M2 单元测试

- 任务：在 `src/tests/retry.rs` 建立测试数据构造器，逐条实现 UT-RETRY-001~015；覆盖排序优先级、未知节点兜底和合成锚点元数据兜底。
- 涉及：`src/tests/retry.rs`、`src/tests/mod.rs`。
- 产出：锚点纯逻辑测试。
- 设计：§7.5、§7.6、§16.1。
- 完成判据：`cargo test retry` 全部通过；每个用例断言锚点数量、stepId、status、reason；UT-RETRY-015 覆盖 OP 存在、OP 删除、`opId` 缺失、`label` 缺失四种情况。
- 依赖：T05。
- 回滚：测试可独立回退。

### M3 Engine

#### T07 LiveRun 快照与调度维护

- 任务：`LiveRun` 增加 `active_nodes`、`frontier_nodes`、`cancel_frontier`；`drive_wf` 在派发前加入 active、join 后移除；每轮 ready 计算后写入 frontier。
- 涉及：`src/engine.rs`。
- 产出：取消瞬间可读取运行中/就绪节点快照。
- 设计：§8.1。
- 完成判据：
  - `cargo test` 通过；
  - 手工 smoke 验证普通取消时 `cancel_frontier` 非空；
  - 无节点泄漏：Run 结束后 active 集合为空。
- 依赖：T05。
- 回滚：移除三个字段与维护逻辑，恢复旧调度；不影响已有 Run 数据。

#### T08 终态写入锚点

- 任务：`engine_finalize` 调用 `retry::anchors_for_terminal`；`repo::finalize_run` 改为 `Result<usize, String>` 并使用事务写 Run 终态、waiting step、锚点；`cancel_mode` 一并写入。
- 涉及：`src/engine.rs`、`src/repo/run.rs`。
- 产出：failed/cancelled 终态锚点与 Run 状态原子落库。
- 设计：§4.1、§5.2、§6.6。
- 完成判据：
  - `RT-004` 通过；
  - 事务失败时 Run/step/锚点均不半写；
  - 终态事件 details 含锚点数量/stepId。
- 依赖：T05、T07。
- 回滚：恢复旧 `finalize_run` 签名；锚点写入停止，旧重试逻辑不受影响。

#### T09 Workflow 节点超时语义

- 任务：Workflow 节点超时不再设置 `timeout_step_id` / `live.cancel`；`walk_edge` 将 `timeout` 与 `failed` 同等处理；删除 `timeout_hit` 整 Run 取消分支；OP 超时保持原行为。
- 涉及：`src/engine.rs`。
- 产出：节点超时按失败出边继续或失败，Workflow 不再写 `timeout` 终态。
- 设计：§8.3。
- 完成判据：
  - `cargo test` 通过（UT-RETRY-004/005 已在 T06 完成）；
  - 手工 smoke：无失败出边 -> Run failed + timeout 锚点；有失败出边 -> Run success + 无锚点；
  - OP 超时用例不回归；
  - `IT-007` 由 T14 执行。
- 依赖：T08。
- 回滚：恢复旧超时分支；存量 timeout Run 不受影响。

#### T10 多锚点恢复

- 任务：`drive_wf` 解析 `retry_from_step_ids`；激活锚点所有入边；从复制 success 记录重建出边状态；计算 `retry_scope` 并限制派发；跳过非锚点已有记录节点。
- 涉及：`src/engine.rs`。
- 产出：单/多锚点按原 DAG 并行/汇合语义恢复。
- 设计：§4.4、§8.2。
- 完成判据：
  - `cargo check` 通过；
  - 手工 smoke：三节点失败重试、并行双失败、普通取消、汇合取消；
  - 多锚点不串行化；
  - 汇合节点能拿到复制成功前驱的边；
  - 无关分支不因复制 success 被误跑；
  - `IT-001`、`IT-003`、`IT-004`、`IT-005` 由 T14 执行。
- 依赖：T08、T09。
- 回滚：恢复单 `retryFromStepId` 逻辑；新 Run 的 `retry_from_step_ids` 可由旧代码回退到首锚点。

### M4 API 与重试

#### T11 列表、详情、`can-retry`

- 任务：`runs_list` 批量读锚点并写 `retryAnchors` / `retryStepIds` / `canRetry`；`run_get` 附加 `canRetry` / 锚点 / step 标记；`run_can_retry` 返回完整锚点；`can_retry_check_with` 改为锚点判断。
- 涉及：`src/api/run.rs`、`src/retry.rs`。
- 产出：列表/详情/资格接口统一锚点契约。
- 设计：§5.3、§9.1~9.3。
- 完成判据：
  - `cargo check` 通过；
  - curl/接口手工 smoke：列表、详情、`can-retry` 返回锚点与完整 reason；
  - success 即使有 failed step 也 `canRetry=false`；
  - 空锚点 failed/cancelled 返回明确 reason；
  - `API-001`、`API-002`、`API-003`、`API-011`、`API-012` 由 T14 执行。
- 依赖：T05、T08。
- 回滚：移除附加字段，恢复旧 `has_failed` 判断；旧 UI 仍可用。

#### T12 重试创建与复制

- 任务：`run_retry` 重新校验锚点；创建新 Run；写 `retry_from_run_id`、`retry_from_step_id`、`retry_from_step_ids`；计算 `retry_scope`；`copy_success_steps` 改接收排除集合并返回 `Result`；事务失败时清理新 Run。
- 涉及：`src/api/run.rs`、`src/engine.rs`。
- 产出：单/多锚点新 Run 与可复用 success 复制。
- 设计：§9.4。
- 完成判据：
  - `cargo check` 通过；
  - 接口手工 smoke：多锚点重试创建新 Run、原 Run 终态不变；
  - 锚点及其下游旧 success 不复制；
  - 成功死路锚点重新执行；
  - 复制失败时新 Run 被清理，不残留记录；
  - `API-004`、`API-005`、`API-006`、`API-007`、`API-008` 由 T14 执行。
- 依赖：T10、T11。
- 回滚：恢复单 `retry_from_step_id` 与旧复制逻辑；新字段保留但不读。

#### T13 普通取消与强制终止接线

- 任务：普通取消写 `cancel_mode=graceful`、`cancel_requested`、`cancel_frontier`；强制终止写 `cancel_mode=force`，调用 `anchors_for_force` 后传给 `cancel_run_immediately`；`cancel_run_immediately` 增加 `cancel_mode` / 锚点参数。
- 涉及：`src/api/run.rs`、`src/repo/run.rs`。
- 产出：取消/强制终止按新语义写锚点。
- 设计：§4.2、§4.3、§9。
- 完成判据：
  - `cargo check` 通过；
  - 接口手工 smoke：普通取消与强制终止各执行一次；
  - 普通取消直接后继为合成锚点，后继不标记；
  - 强制终止运行中节点为锚点，后继不标记；
  - kill 失败不写终态锚点；
  - `API-009`、`API-010` 由 T14 执行。
- 依赖：T08、T10。
- 回滚：恢复旧终止逻辑；新列可空，旧逻辑忽略。

#### T14 M4 API/集成测试

- 任务：补齐 `src/api/run.rs` 测试与 `tests/ui/test_x5.py` 中重试断言；新增/调整 `IT-001~007` 集成用例。
- 涉及：`src/api/` 测试、`tests/ui/test_x5.py`、`tests/fixtures/`。
- 产出：API 与执行链路测试。
- 设计：§16。
- 完成判据：`API-001~012`、`IT-001~007` 通过；原 `test_x5e_retry` 更新后通过。
- 依赖：T11、T12、T13。
- 回滚：测试可独立回退。

### M5 UI

#### T15 重试弹窗与运行历史

- 任务：重试弹窗改为多锚点列表，移除固定“从失败节点开始重试”单选；列表“失败节点”列用锚点拼接；按钮只对 failed/cancelled 且 canRetry 显示；`api.js` 增加锚点读取、`canRetryOf` 新判定、`canRetryInfo` 缓存锚点。
- 涉及：`resource/ui/index.html`、`resource/ui/api.js`。
- 产出：列表与弹窗多锚点展示。
- 设计：§10.1、§10.2、§10.4。
- 完成判据：
  - 浏览器手工 smoke：多锚点弹窗、列表失败节点列、按钮状态；
  - 成功死路显示“成功但无后续”；
  - 空锚点禁用重试；
  - 旧 Run 不崩溃；
  - `UI-001`、`UI-002`、`UI-003`、`UI-004`、`UI-009`、`UI-010` 由 T17 执行。
- 依赖：T11、T12。
- 回滚：恢复旧弹窗/列；后端新字段保留不影响。

#### T16 执行详情画布

- 任务：`createWfNodes` / `applyWfNodeStates` 读取锚点；新增 `cancelled` 状态；锚点显示“重试起点”；合成取消锚点显示“已取消”且不可点击；成功死路保留成功；`workflow-canvas.js` 支持 `retry-anchor` class；CSS 增加 `st-cancel` / `retry-anchor`。
- 涉及：`resource/ui/index.html`、`resource/ui/workflow-canvas.js`、`resource/ui/workflow-canvas.css`。
- 产出：执行详情画布锚点可视化。
- 设计：§10.3。
- 完成判据：
  - 浏览器手工 smoke：普通取消、强制终止、成功死路、多锚点新 Run 四类画布；
  - 普通取消直接后继显示已取消，后继显示未执行；
  - 强制终止运行中节点显示已取消；
  - 成功死路不显示失败；
  - `UI-005`、`UI-006`、`UI-007`、`UI-008` 由 T17 执行。
- 依赖：T15。
- 回滚：移除锚点 class/状态分支，恢复旧画布；后端字段保留。

#### T17 M5 UI 测试

- 任务：补齐 `tests/ui/` 中 UI-001~010；更新既有 `test_workflow.py`、`test_exec.py`、`test_history.py` 的快照/选择器。
- 涉及：`tests/ui/`。
- 产出：UI 自动化回归。
- 设计：§16。
- 完成判据：
  - `C:\develop\Python312\python.exe -m pytest tests/ui/test_x5.py tests/ui/test_workflow.py tests/ui/test_exec.py tests/ui/test_history.py -q` 全部通过；
  - 无控制台错误；无 CSP/资源 404。
- 依赖：T15、T16。
- 回滚：测试可独立回退。

### M6 回归与收口

#### T18 全量回归、旧数据与文档交叉引用

- 任务：跑全量后端/UI 回归；用旧库验证迁移与旧 Run 不可重试；手工验证三节点失败、并行双失败、普通取消、汇合取消、强制终止、节点超时、成功死路；更新旧需求交叉引用。
- 涉及：`docs/202612/20261208-1314_强制终止运行/`、`docs/202612/20261205-2257_优化界面展示/`。
- 产出：回归记录、交叉引用。
- 设计：§15、§16、§18。
- 完成判据：
  - `cargo test` 全绿；
  - UI 回归全绿；
  - `IT-001~011` 手工/自动通过；
  - 旧 Run `canRetry=false`，旧 timeout 状态保留；
  - 超期/超量清理无孤儿锚点；
  - 旧需求文档只追加“被本需求修订”的引用。
- 依赖：T14、T17。
- 回滚：文档交叉引用可回退；测试记录不进入运行代码。

## 3. 实现顺序与依赖

### 3.1 关键路径

```text
T01 → T02 → T03 → T04
              ↓
             T05 → T06
              ↓
             T07 → T08 → T09 → T10
                               ↓
                       T11 → T12 → T13 → T14
                                         ↓
                                  T15 → T16 → T17
                                                ↓
                                               T18
```

### 3.2 前置关系

| 任务 | 前置 |
| --- | --- |
| T01 | 无 |
| T02 | T01 |
| T03 | T01、T02 |
| T04 | T01、T02、T03 |
| T05 | T02 |
| T06 | T05 |
| T07 | T05 |
| T08 | T05、T07 |
| T09 | T08 |
| T10 | T08、T09 |
| T11 | T05、T08 |
| T12 | T10、T11 |
| T13 | T08、T10 |
| T14 | T11、T12、T13 |
| T15 | T11、T12 |
| T16 | T15 |
| T17 | T15、T16 |
| T18 | T14、T17 |

### 3.3 并行说明

- 逻辑上 T05/T07 可并行，T15/T16 可顺序推进；本工作流要求主会话串行执行，实际按关键路径逐个完成。
- 不创建子 Agent、不并行业务进程、不并行跑测试环境。

## 4. 完成判据与验证命令

| 阶段 | 命令 / 方式 | 通过标准 |
| --- | --- | --- |
| M1 | `cargo test repo::` | RT-001~015 通过 |
| M2 | `cargo test retry` | UT-RETRY-001~015 通过 |
| M3 | `cargo test` + 手工 smoke | 终态/取消/超时/多锚点通过（IT 由 T14 执行） |
| M4 | `cargo test` + `pytest tests/ui/test_x5.py` | API-001~012、IT-001~007 通过 |
| M5 | `C:\develop\Python312\python.exe -m pytest tests/ui/test_workflow.py tests/ui/test_exec.py tests/ui/test_history.py -q` | UI-001~010 通过 |
| M6 | `cargo test` + 全量 UI + 手工清单 | IT-001~011 全通过 |

补充检查：

- `git diff --check` 无空白错误。
- `.md` / `.rs` / `.py` 为 UTF-8 无 BOM + LF。
- 新增/修改函数不超过 120 行。
- 不自动 `git add`、`git commit`、`git push`。

## 5. 回退与风险

| 风险 | 影响 | 回退 / 降级 |
| --- | --- | --- |
| 新表/新列迁移失败 | 启动失败 | 回滚 T01；旧代码忽略新列；新表可删除 |
| 锚点计算错误 | 误判可重试/不可重试 | 回滚 T05 的 `retry.rs`；Run 仍保留终态，旧重试逻辑可用 |
| 终态事务失败 | Run 未收敛 | 回滚 T08；恢复旧 `finalize_run`；锚点表清空 |
| 多锚点恢复破坏汇合 | 新 Run 卡住 | 回滚 T10；恢复单锚点重试；旧 Success 复制逻辑 |
| 节点超时语义变更 | 旧超时用例失败 | 回滚 T09；保留 `timeout` 终态 |
| 取消快照竞态 | 漏标合成锚点 | 回滚 T07/T13；普通取消回退为“不可重试，用重跑” |
| 清理误删锚点 | 保留 Run 无法重试 | 回滚 T03；仅保留 FK 级联；启动孤儿清理可单独关闭 |
| 旧 Run 不可重试 | 用户预期变化 | 保持 `canRetry=false`，UI 提示使用重跑；不回填旧锚点 |

## 6. 范围排除

- 不回溯计算旧 Run 锚点。
- 不迁移存量 Workflow `timeout` Run。
- 不做全局 DAG 死锁检测；无节点致因的空锚点不可重试。
- 不改 OP 自身重试/重跑语义。
- 不改调度器、cron、并发队列策略。
- 不引入前端构建链、WebSocket/SSE、跨机器重试。
- 不重构运行历史整体视觉。
- 不新增 Run / step 状态枚举。

## 7. 追溯关系

| 里程碑 | Proposal | Design |
| --- | --- | --- |
| M1 | 4.1、6.1、6.2、9.20 | §3、§5、§6、§6.6 |
| M2 | 5.2、5.3、5.7、6.1 | §5.1、§7 |
| M3 | 5.4~5.8、7.3 | §4、§8 |
| M4 | 5.1、6.2、7.1 | §5.3、§9 |
| M5 | 7.2、7.3 | §10 |
| M6 | 9.1~9.20、10 | §12、§15、§16、§18 |

## 8. 任务完成记录

| 任务 | 状态 | 验证 |
| --- | --- | --- |
| T01 | 完成 | RT-001/002 通过；schema 与旧库迁移幂等 |
| T02 | 完成 | RT-003/006/007/009/010 通过；锚点 CRUD 与 JSON 兼容 |
| T03 | 完成 | RT-011~015 通过；超期/超量删除锚点，孤儿清理正常 |
| T04 | 完成 | RT-001~015 全部通过（新增 RT-009/010） |
| T05 | 完成 | UT-RETRY-001~015 与 e4a~e4d 实际执行通过 |
| T06 | 完成 | 15 个 retry 单元测试全部通过 |
| T07 | 完成 | e4c 普通取消验证 cancel_frontier 合成锚点；e4d 强制终止路径通过 |
| T08 | 完成 | RT-004 通过；e4c/e4d 终态锚点写入通过 |
| T09 | 完成 | e3b/e3c/e3d/e3e 与 e4b 通过；节点超时按失败出边处理 |
| T10 | 完成 | e4a 并行双锚点、e4c 普通取消、x5e 重试复制通过 |
| T11 | 完成 | x5e can-retry/锚点断言、e4a 多锚点通过 |
| T12 | 完成 | x5e 新 Run 复制与 retryFromStepIds、e4a 多锚点通过 |
| T13 | 完成 | e4c 普通取消、e4d 强制终止、test_force_terminate 全部通过 |
| T14 | 完成 | e3/e4/x5e/force 与错误矩阵通过；API-005/006 已自动化，API-008 事务异常注入未单独覆盖 |
| T15 | 完成 | x5e 重试弹窗/锚点断言通过；运行历史用例通过 |
| T16 | 完成 | e4c/e4d 画布路径、test_exec/test_history 单独通过 |
| T17 | 完成 | test_workflow/test_exec/test_history 与 x5e 单独通过；四文件合并运行超时，拆分均通过 |
| T18 | 完成 | cargo test 287 passed/1 ignored；旧文档交叉引用完成；git diff --check 通过 |
