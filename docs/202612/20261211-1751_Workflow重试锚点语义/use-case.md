# Workflow 重试锚点语义 —— 用例说明

## 1. 角色与对象

| 角色 / 对象 | 说明 |
| --- | --- |
| 用户 | 在运行历史或执行详情中查看 Workflow 结果、发起重试或重跑 |
| Web UI | 展示列表、详情、锚点、重试弹窗；不自行决定锚点 |
| API | 校验可重试资格、创建新 Run、返回锚点 |
| Engine | 执行 Workflow、计算终态锚点、按锚点恢复调度 |
| Workflow Run | 一次 Workflow 执行记录，含多个 step 记录 |
| 锚点 | 导致 Run 无法继续的节点；可为空、单个或多个 |
| 重试 | 基于终态 Run 新建 Run，从锚点集合开始执行 |
| 重跑 | 基于最新 Workflow 定义从 Start 全量执行 |

## 2. 用例总览

| 编号 | 名称 | Run 终态 | 锚点 | 是否可重试 | 对应验收 |
| --- | --- | --- | --- | --- | --- |
| UC-01 | 失败被失败分支接住 | success | 无 | 否 | 1、2 |
| UC-02 | 失败且无失败出边 | failed | 单锚点 | 是 | 3 |
| UC-03 | 成功死路 | failed | 单锚点 | 是 | 4 |
| UC-04 | 节点超时 | failed / success | 视失败出边 | 视情况 | 5、6、18 |
| UC-05 | 并行多阻塞 | failed | 多锚点 | 是 | 7、8 |
| UC-06 | 普通取消单运行节点 | cancelled | 直接后继 | 是 | 9 |
| UC-07 | 普通取消多运行节点 / 汇合 | cancelled | 直接后继并集 | 是 | 10 |
| UC-08 | 强制终止 | cancelled | 运行中节点 | 是 | 11、12 |
| UC-09 | 多锚点重试 | - | 多锚点 | 是 | 15、16 |
| UC-10 | 不可重试 | success / timeout / 运行中 / 空锚点 | - | 否 | 13、14、19 |
| UC-11 | 列表与详情展示 | failed / cancelled | 多锚点 | - | 17 |
| UC-12 | 历史保留清理 | 任意终态 | 随 Run 删除 | - | 20 |

## 3. UC-01 失败被失败分支接住

### 前置条件

- Workflow：`A → B`；`B` 成功走 `C`，`B` 失败走 `D`；`C`、`D` 执行后到 End。
- `B` 执行失败，失败出边激活，`D` 执行成功。

### 主流程

1. Engine 执行 `A` 成功。
2. Engine 执行 `B`，`B` 返回 `failed`。
3. `walk_edge` 按 `failed` 只激活 `B` 的失败出边，目标 `D` 入队。
4. Engine 执行 `D` 成功，到达 End。
5. `engine_finalize` 写 Run `success`，锚点为空。
6. UI 列表/详情显示成功，不显示重试入口。
7. 如果用户需要再次执行，只能使用“重跑”。

### 异常分支

- `D` 也失败且无失败出边：`D` 成为锚点，Run `failed`，进入 UC-02。
- `D` 成功但未到 End、无后续：`D` 成为成功死路锚点，进入 UC-03。

### 后置条件

- `B` 的 `status=failed`，但不在 `run_retry_anchors` 中。
- `canRetry=false`。

## 4. UC-02 失败且无失败出边

### 前置条件

- Workflow：`A → B`；`B` 没有 `on_failure` 出边，也没有其他失败分支。
- `B` 执行失败。

### 主流程

1. `A` 成功，`B` 执行。
2. `B` 返回 `failed`。
3. `walk_edge` 没有可激活失败出边，置 `run_failed=true`。
4. 没有其他可运行节点，Engine 以 `failed` 收敛。
5. `engine_finalize` 计算锚点：`B` 为 `failed_no_outgoing`。
6. 写入 `run_retry_anchors` 与 Run 终态。
7. UI 列表“失败节点”显示 `B`，重试按钮可用。
8. 用户点击重试，弹窗显示“将从以下 1 个节点开始重试：B（失败，无可用失败分支）”。
9. 新 Run 从 `B` 开始，`A` 的成功记录被复制。

### 异常分支

- `B` 有失败出边但目标节点不存在：按无可用失败出边处理，`B` 为锚点。
- Workflow 已被删除：`canRetry=false`，提示使用重跑。

### 后置条件

- 原 Run 仍为 `failed`，不被修改。
- 新 Run `retry_from_run_id=原 Run`，`retry_from_step_ids=["B"]`。

## 5. UC-03 成功死路

### 前置条件

- Workflow：`A → B`；`B` 成功后没有 `on_success` 出边，也没有指向 End。
- `B` 执行成功。

### 主流程

1. `A` 成功，`B` 执行。
2. `B` 返回 `success`。
3. `walk_edge` 没有可激活出边，`end_ok=false`。
4. 没有其他可运行节点，Engine 以 `failed` 收敛。
5. `engine_finalize` 计算锚点：`B` 为 `success_no_outgoing`。
6. UI 列表显示 `B`；详情画布 `B` 仍显示“成功”，同时有“重试起点”标记。
7. 重试弹窗显示“B（成功但无后续）”。
8. 新 Run 重新执行 `B`，不复制 `B` 的旧成功记录。

### 异常分支

- `B` 成功且指向 End：不是锚点，Run `success`，进入 UC-01 的“不可重试”结果。
- `B` 成功且有一个后继但后继未执行：`B` 不是锚点；若后继因其他前驱未完成而阻塞，按全局死锁处理，锚点为空、不可重试。

### 后置条件

- `B` 的 `status=success`，同时是锚点。
- UI 不得把 `B` 显示为“失败”。

## 6. UC-04 节点超时

### 前置条件

- Workflow：`A → B`；`B` 配置超时；`B` 可能配置失败出边。

### 主流程 A：超时无失败出边

1. `B` 执行超时，`run_node_once` 返回 `timeout`。
2. Engine 不再取消整个 Run，`walk_edge` 按失败出边处理。
3. 没有失败出边，`run_failed=true`。
4. Run 以 `failed` 收敛，`B` 为 `timeout_no_outgoing` 锚点。
5. 重试从 `B` 开始。

### 主流程 B：超时有失败出边

1. `B` 超时，失败出边激活 `D`。
2. `D` 执行成功并到 End。
3. Run `success`，`B` 不是锚点。
4. 不显示重试入口。

### 异常分支

- OP 自身超时：保持现有 OP 超时语义，Run 可落 `timeout`；不进入 Workflow 锚点逻辑。
- 存量 Workflow `timeout` Run：不迁移、不可重试，UI 保留旧超时提示。

### 后置条件

- 新 Workflow 执行不再写 `status=timeout`。
- 节点 `timeout` 状态保留，参与失败出边判断。

## 7. UC-05 并行多阻塞

### 前置条件

- Workflow 有并行分支 `A → B`、`A → C`，两个分支都无失败出边。
- `B`、`C` 并行执行。

### 主流程

1. `B` 失败，`C` 仍在运行。
2. Engine 记录 `B` 为阻塞节点，但不立即结束整个 Workflow。
3. 等待 `C` 完成。
4. `C` 也失败且无失败出边。
5. 所有可运行节点结束，Run 以 `failed` 收敛。
6. `engine_finalize` 计算锚点：`B`、`C` 均为 `failed_no_outgoing`。
7. 重试弹窗列出 `B`、`C` 两个锚点。
8. 新 Run 同时恢复 `B`、`C`，保持并行调度。

### 异常分支

- `B` 失败后用户强制终止：`C` 变为 `cancelled`，`B`、`C` 都进入锚点集合，进入 UC-08。
- `B` 失败，`C` 成功且到 End：Run 仍 `failed`，锚点为 `B`；`C` 的成功记录可复制。

### 后置条件

- 锚点集合包含全部阻塞节点，不只最后一个失败节点。
- 重试不串行化并行分支。

## 8. UC-06 普通取消单运行节点

### 前置条件

- Workflow：`A（已完成） → B（运行中） → C（未开始） → D（未开始）`。
- 用户发起普通取消（非强制）。

### 主流程

1. API 读取 `LiveRun.active_nodes` 和 `frontier_nodes`，写入 `cancel_frontier` 快照。
2. API 设置 `cancel_mode='graceful'`。
3. API 将 `B` 的 step 记录标记 `cancel_requested=1`。
4. API 将 waiting step 置 `cancelled`，Run 进入 `terminating`。
5. Engine 停止派发，等待 `B` 完成。
6. `B` 执行成功。
7. `engine_finalize` 读取 `cancel_requested` 的 `B`，其成功出边直接目标是 `C`，`C` 无记录。
8. 生成合成锚点 `C`，`status=cancelled`、`reason=cancelled_successor`。
9. Run 收敛 `cancelled`。
10. 详情画布：`B` 成功，`C` 显示“已取消 · 重试起点”，`D` 显示“未执行”。
11. 重试从 `C` 开始，`B` 的成功记录复制到新 Run。

### 异常分支

- `B` 在取消过程中失败，且没有失败出边：`B` 自身成为锚点，`C` 不作为锚点。
- `B` 失败但有失败出边到 `D`：`D` 成为 `cancelled_successor` 锚点。
- `B` 直接指向 End：没有直接后继，不产生锚点；Run 不可重试。
- `B` 有多个直接后继：全部生成锚点，进入 UC-07。

### 后置条件

- `C` 没有 step 记录，但存在锚点记录。
- `D` 既没有 step 记录，也不是锚点。

## 9. UC-07 普通取消多运行节点 / 汇合

### 前置条件

- Workflow 有并行分支：`B`、`C` 同时运行，`B → D`、`C → D`，`D` 是汇合节点。
- 用户发起普通取消。

### 主流程

1. API 快照 `active_nodes={B,C}`，写 `cancel_frontier`。
2. `B`、`C` 均标记 `cancel_requested=1`，Run 进入 `terminating`。
3. Engine 等待 `B`、`C` 完成。
4. `B`、`C` 均成功。
5. `engine_finalize` 分别取 `B`、`C` 的成功出边直接目标，均为 `D`。
6. 去重后生成一个合成锚点 `D`，`reason=cancelled_successor`。
7. `D` 的后继 `E` 保持未开始，不是锚点。
8. 重试从 `D` 开始，`B`、`C` 的成功记录复制到新 Run。
9. `drive_wf` 激活 `D` 的所有入边，并重建 `B`、`C` 的出边状态，`D` 正常触发。

### 异常分支

- `B`、`C` 的直接后继不同：生成多个锚点，全部恢复。
- 一个分支直接到 End，另一个到 `D`：只生成 `D` 的锚点；End 分支无锚点。
- `D` 已有记录（例如在取消前已开始）：不生成合成锚点；按 `D` 自身完成状态计算。

### 后置条件

- 锚点按 stepId 去重，不重复。
- 重试新 Run 的 `retry_step_ids` 包含 `D`。

## 10. UC-08 强制终止

### 前置条件

- Workflow：`A（已完成） → B（运行中） → C（未开始）`。
- 用户选择强制终止。

### 主流程

1. API 停止派发，读取运行中 `B`。
2. `kill_tree` 杀死 `B` 的进程。
3. `B` 的 step 置 `cancelled`。
4. `anchors_for_force` 生成 `B` 的 `cancelled_running` 锚点。
5. 如果存在既有 `failed` / `timeout` 且无出边的节点，一并加入。
6. `cancel_run_immediately` 写 `cancel_mode='force'`、锚点、Run `cancelled`。
7. 详情画布：`B` 显示“已取消 · 重试起点”，`C` 显示“未执行”。
8. 重试从 `B` 开始，不是从 `C` 开始。

### 异常分支

- 某个运行中节点 kill 失败：Run 进入 `terminating`，不写终态锚点，返回 `FORCE_TERMINATE_FAILED`。
- 强制终止时 `B` 刚好执行完成：以实际 step 状态为准；如果 `B` 已 success，则不作为 `cancelled_running` 锚点。

### 后置条件

- 被终止的运行中节点全部在锚点集合。
- 被终止节点的后继不加入锚点。

## 11. UC-09 多锚点重试

### 前置条件

- 原 Run 为 `failed` 或 `cancelled`，锚点集合有 2 个节点 `B`、`C`。
- Workflow 版本与 Run 记录一致，`needsUpdate=false`。

### 主流程

1. 用户点击重试。
2. UI 调用 `/can-retry` 或使用列表/详情返回的 `canRetry`。
3. 弹窗列出 `B`、`C` 及各自状态/原因。
4. 用户确认。
5. API 重新读取 Run、Workflow、锚点，校验资格。
6. API 创建新 Run，写 `retry_from_run_id`、`retry_from_step_ids=["B","C"]`。
7. API 计算 `retry_scope = {B,C 及其下游}`。
8. API 复制旧 Run 的 success 记录，排除 `retry_scope`。
9. API spawn 新 Run。
10. Engine 解析多锚点，激活 `B`、`C` 的所有入边。
11. Engine 从复制的 success 记录重建出边状态。
12. Engine 只派发 `retry_scope` 内节点。
13. 新 Run 按原并行/汇合语义执行。

### 异常分支

- 锚点为空：返回 409，不创建新 Run。
- Workflow 版本不一致：返回 409，提示重跑。
- 全局 waiting 队列满：返回 409 `CONCURRENCY_CONFLICT`。
- 复制 success 失败：新 Run 置 `cancelled`，返回 500，不 spawn。
- 客户端传入锚点：忽略，以服务端计算为准。

### 后置条件

- 原 Run 终态不变。
- 新 Run 有多个 `retryFromStepIds`。
- 新 Run 不包含锚点及其下游的旧 success 记录。

## 12. UC-10 不可重试

### 前置条件

以下任一情况：

- Run `success`；
- Run `waiting` / `running` / `terminating`；
- Run `failed` / `cancelled` 但锚点为空；
- Workflow 已删除 / 版本不一致 / `needsUpdate=true`；
- 存量 `timeout` Run；
- `target=op`。

### 主流程

1. UI 调用 `/can-retry` 或读取列表 `canRetry`。
2. API 返回 `canRetry=false` 和明确 reason。
3. UI 重试按钮置灰或隐藏，title 显示原因。
4. 用户仍可对终态 Run 使用“重跑”（如果 target 存在）。

### 异常分支

- 用户绕过 UI 直接 `POST /retry`：API 返回 409 `RETRY_NOT_ALLOWED`，不创建空 Run。
- 锚点表查询失败：API 返回 500，不降级为“可重试”。

### 后置条件

- 不产生新的 Run。
- 原 Run 不被修改。

## 13. UC-11 列表与详情展示

### 前置条件

- Run 已有锚点数据（新终态 Run）。

### 主流程

1. 列表接口批量返回每个 Run 的 `retryAnchors`、`retryStepIds`、`canRetry`。
2. 列表“失败节点”列：
   - 1 个锚点显示节点名；
   - 2-3 个显示 `A、B`；
   - 超过 3 个显示 `A、B 等 N 个`。
3. 详情接口返回完整锚点和 step 的 `isRetryAnchor`。
4. 详情顶部：
   - `failed`：显示“执行失败。重试起点: …”；
   - `cancelled`：显示“执行已取消。重试起点: …”；
   - 无锚点：显示“没有可重试的阻塞节点，可使用重跑。”
5. 画布：
   - 锚点有“重试起点”文字/高亮；
   - 普通取消直接后继显示“已取消”；
   - 强制终止运行中节点显示“已取消”；
   - 后继显示“未执行”；
   - 成功死路保持“成功”，不显示失败。
6. 重试弹窗按后端锚点顺序列出全部锚点。

### 异常分支

- 旧 Run 没有锚点：列表显示 `-`，重试按钮禁用，使用重跑。
- 锚点 step 找不到 Workflow 节点：UI 仍按锚点名展示，不崩溃；详情画布不渲染未知节点。

### 后置条件

- UI 不自行拼装锚点。
- 成功死路不被显示为失败。

## 14. UC-12 历史保留清理

### 前置条件

- 数据库中存在已终态 Run，部分 Run 有锚点记录。
- 已配置运行历史保留策略：保存时长、单 Job 最大条数、整体最大条数。

### 主流程

1. Engine 定时调用 `cleanup_history`。
2. 按保存时长选出超期终态 Run。
3. `delete_runs` 删除 `job_runs` 记录；锚点表通过 `ON DELETE CASCADE` 删除对应锚点。
4. `delete_runs` 再执行一次 `DELETE FROM run_retry_anchors WHERE run_id=?` 兜底，防止外键未生效或异常中断留下孤儿。
5. 按单 Job 最大条数继续清理，复用同一条删除路径。
6. 按整体最大条数继续清理，复用同一条删除路径。
7. 启动时执行一次孤儿清理：删除 `run_id` 不在 `job_runs` 中的锚点。
8. 清理日志记录删除 Run 数、孤儿锚点数。

### 异常分支

- 删除 `job_runs` 失败：不先删锚点；该 Run 保留，下一轮继续清理。
- 锚点兜底删除失败：记录错误，启动孤儿清理后续兜底。
- 在途 Run：不进入清理集合，锚点不删除。

### 后置条件

- 被清理 Run 的锚点记录全部删除。
- 不存在 `run_id` 指向已删除 Run 的锚点。
- 保留的 Run 锚点不受影响。

## 15. 验收标准追溯

| 验收标准 | 用例 |
| --- | --- |
| 1. 最终 success 即使中间 failed 也不可重试 | UC-01、UC-10 |
| 2. B 失败走 D，D 成功结束，B 不是锚点 | UC-01 |
| 3. B 失败无失败出边，B 是唯一锚点 | UC-02 |
| 4. B 成功无出边、无 End，B 是成功死路锚点 | UC-03 |
| 5. B 超时无失败出边，B 是锚点 | UC-04 |
| 6. B 超时有失败出边并成功，B 不是锚点 | UC-04 |
| 7. 并行一个失败、其他仍运行，不立即结束 | UC-05 |
| 8. 并行多失败，弹窗列出全部锚点并全部重试 | UC-05、UC-09 |
| 9. 普通取消 B 完成，C 为 cancelled 锚点，D 未开始 | UC-06 |
| 10. 普通取消多运行节点，直接后继并集去重 | UC-07 |
| 11. 强制终止 B 为 cancelled 锚点，C 未开始 | UC-08 |
| 12. 强制终止同时有失败节点和运行中节点 | UC-08 |
| 13. failed/cancelled 空锚点不可重试 | UC-10 |
| 14. waiting/running/terminating 不可重试 | UC-10 |
| 15. 新 Run 记录 retry_from_run_id 和多个 retry_step_ids | UC-09 |
| 16. 复制 success，排除锚点及下游；成功死路重跑 | UC-03、UC-09 |
| 17. 列表/详情展示多锚点、状态、成因 | UC-11 |
| 18. 新执行不再产生 Workflow timeout | UC-04 |
| 19. 存量取消/强制终止/重跑/重试回归 | UC-06、UC-07、UC-08、UC-09、UC-10 |
| 20. 超期/超量清理同步删除锚点，启动清理孤儿 | UC-12 |

## 16. 用例约束

- 所有“重试”用例都不修改原 Run。
- 所有“锚点”用例都由服务端计算，UI 只展示。
- 普通取消与强制终止的锚点差异不可混用。
- 成功死路锚点必须保留 `success` 状态展示。
- 只标记直接边界，不递归标记下游。
