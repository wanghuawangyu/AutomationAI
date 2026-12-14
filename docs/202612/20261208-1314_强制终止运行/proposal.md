# 强制终止运行 —— 需求提案

> 修订说明（2026-12-11）：本文的取消/失败节点语义已被需求 `20261211-1751_Workflow重试锚点语义` 扩展；重试起点的唯一判定与多锚点记录以新需求文档为准。
>
> 修订说明（2026-12-14）：OP 执行详情页的终止入口补充自动刷新口径——Run 已自动刷新为终态（成功 / 失败 / 超时 / 已取消）时，右上角不得残留「终止 / 强制终止」按钮；详见 `design.md` 补充（2026-12-14）与 `test-case.md` UI-FT-01。
>
> 修订说明（2026-12-14 二次，原子级口径）：执行详情的终止入口跟随**当前查看执行记录的状态**——wf run 仍在运行后续节点（`run.status=running`）时，已完成节点的原子详情同样不得残留终止按钮；终止操作的目标仍为整个 Run。详见 `design.md` 补充（2026-12-14）修订二。


## 1. 背景

现有运行历史只支持“普通终止”：

- Workflow Run 提交终止后，停止派发新步骤、把仍在 `waiting` 的步骤置 `cancelled`，但**不 kill 正在运行的 OP**；只要还有在跑 OP，Run 先进入 `terminating`，等在跑 OP 自然收敛后才落 `cancelled`。
- target=OP 的 Run，其 OP 步骤已经 `running` 时，普通终止直接返回 `409 RUN_NOT_TERMINABLE`，因为既有设计把 OP 视为最小原子执行单元。
- 现有 `WorkerHandle.abort` 主要服务于 OP 自身 `timeoutSeconds`，既有文档明确“用户终止不使用 `WorkerHandle.abort`”。

当 OP 长时间不结束、卡死或产生持续副作用时，用户没有立即止损手段，只能等待自然结束或重启服务。本次新增一条真正杀死在跑 OP 子进程的**强制终止**路径。

强制终止还需要解决两个收尾问题：被杀步骤已经产生的 stdout/stderr 不能在落库时丢掉；本次执行在 workspace 生成的 `.main-*` / `.origin-*` 不能依赖脚本自身清理，否则被强杀后会残留。

## 2. 目标

1. 运行历史的终止确认弹窗增加红色“强制终止”入口。
2. 强制终止必须经过输入 `YES` 的二次确认。
3. 强制终止 kill 当前 Run 下全部在跑 OP 的进程树，取消全部 `waiting` 步骤，Run 立即收敛为 `cancelled`。
4. 普通终止与强制终止共用 `POST /api/runs/{runId}/terminate`，通过可选 `force` 参数区分，默认 `false`。
5. 手工强杀的审计差异写入 step 的 `error` 字段：保留已产生的 stderr，并在末尾追加“强制终止”；Run 的 `terminatedBy` 仍沿用 `cancelled`。
6. 服务重启后，自动终止上一次进程遗留的 `running` / `terminating` Run，避免堵塞并发队列。
7. 强制终止时保留脚本已经产生的输出：被 kill 的 running step，`raw_output` 写入 kill 前 stdout，`error` 保留 kill 前 stderr 并在末尾追加“强制终止”，不能只写一个错误而丢掉半截执行结果。
8. 强制终止确认进程退出后，由程序删除本次执行在 workspace 生成的 `.main-*` / `.origin-*` 临时文件；不移动这些文件，也不依赖脚本自身清理。kill 失败的 step 仍 running 时，其结果目录与输出保留，强制终止不主动删除其 `.main/.origin`。

## 3. 术语与状态口径

| 术语 | 口径 |
| --- | --- |
| 普通终止 | 现有行为：不 kill 在跑 OP，停止派发，取消 waiting，必要时经过 `terminating` 后自然收敛 |
| 强制终止 | 杀死当前 Run 下全部在跑 OP 的进程树，取消 waiting，Run 直接落 `cancelled`，不等待 Workflow 自然结束 |
| 被杀步骤 | 强制终止时状态为 `running`、实际收到 kill 的 step |
| 部分输出 | 进程被 kill 前已经写入结果目录的 stdout/stderr；终止后必须回写到 step 结果 |
| 重启自动终止 | 服务启动时，对上次进程遗留的 `running` / `terminating` Run 自动收敛为 `cancelled` |

状态口径：

- Run 仍只使用现有状态枚举：`waiting / running / terminating / success / failed / timeout / cancelled`，不新增状态。
- `terminatedBy` 仍只使用现有枚举：`timeout / cancelled / error`，不新增枚举。
- 手工强制终止的 Run：`status='cancelled'`、`terminatedBy='cancelled'`。
- 手工强制终止的 running step：`status='cancelled'`；`raw_output` 为该 step 被 kill 前的 stdout；`error` 为 kill 前 stderr 末尾追加“强制终止”，无 stderr 时值为“强制终止”。
- 强制终止时被取消的 waiting step：`status='cancelled'`、`error` 不写“强制终止”。
- 重启自动终止的 running step：`status='cancelled'`、`error='服务重启自动终止'`。
- 重启自动终止时被取消的 waiting step：`status='cancelled'`、`error` 不写。

## 4. 范围

### 4.1 纳入范围

- 运行历史列表的终止入口。
- Workflow 执行详情的终止入口。
- 终止确认弹窗与强制终止二次确认弹窗。
- `POST /api/runs/{runId}/terminate` 的 `force` 参数与强制终止分支。
- 在跑 OP 进程树/进程组的 kill 能力。
- 强制终止后的 step / Run 状态收敛与迟到回调抑制。
- 强制终止后的部分输出保留，以及 workspace 下本次执行 `.main-*` / `.origin-*` 的清理。
- 在跑 OP 进程标识的持久化，以及服务启动时的遗留 Run 自动终止。
- 相关后端、前端、集成测试与既有需求文档的口径同步。

### 4.2 不纳入范围

- 不改变普通终止的“不 kill 在跑 OP、Workflow 先 `terminating`”语义。
- 不新增 Run 状态或 `terminatedBy` 枚举。
- 不新增独立审计表、审计页面或运行历史列。
- 不改变重跑、重试、can-retry 的现有规则。
- 不引入 WebSocket / SSE。
- 不改变 OP 详情 1 秒实时输出轮询。
- 不重构运行历史整体视觉。
- 不实现跨机器远程杀进程；只处理本机 daemon 启动的进程。
- 不把 `.main-*` / `.origin-*` 移出 workspace；用户脚本的默认工作目录就是 workspace，移动会改变现有语义。
- 不在服务启动时扫描整个 workspace 清理历史残留；本次先做强制终止成功后的程序内清理，启动扫描作为后续优化。

## 5. 现状与目标差异

| 场景 | 现有普通终止 | 本次强制终止 |
| --- | --- | --- |
| target=OP，step 仍 waiting | 直接取消，Run 落 `cancelled` | 同普通终止；没有进程可杀 |
| target=OP，step 已 running | 返回 `409 RUN_NOT_TERMINABLE` | kill 进程树，step / Run 落 `cancelled` |
| target=Workflow，存在在跑 OP | 进入 `terminating`，等在跑 OP 自然收敛 | 立即 kill 全部在跑 OP，不进入 `terminating` |
| target=Workflow，仅有 waiting | 直接落 `cancelled` | 同普通终止 |
| Run 已 `terminating` | 幂等返回 `ok` | 允许升级为强制终止，kill 剩余在跑 OP |
| 进程杀不掉 | 不涉及 | 返回专用错误，Run 不假收敛，可重试 |

## 6. 功能需求

### 6.1 界面

#### 6.1.1 普通终止弹窗

运行中 Run 点击“终止”后打开现有确认弹窗，底部按钮布局调整为：

```text
[强制终止]                          [确认终止] [取消]
```

- “强制终止”靠左，使用红色 `btn-danger`，是弹窗内唯一的红色危险按钮。
- “确认终止”和“取消”靠右对齐，顺序固定为“确认终止”在前、“取消”在后。
- “确认终止”改为普通主按钮或中性按钮，不再与“强制终止”同时使用红色。
- 两个右侧按钮之间、以及“强制终止”与右侧按钮组之间保留明显间距。
- 弹窗正文继续说明普通终止的后果；另起一行说明强制终止会立即杀死进程，需二次确认。

#### 6.1.2 强制终止二次确认

点击“强制终止”后打开第二个确认弹窗，不覆盖或复用普通终止弹窗：

- 标题：确认强制终止。
- 正文明确：将杀死正在运行的 OP 进程树，未执行步骤全部取消，Run 立即落 `cancelled`，该操作不可撤销。
- 输入框提示：请输入 `YES` 确认。
- 确认按钮文案：确认强制终止。
- 底部按钮：`[取消] [确认强制终止]`。
- 只有输入值去除首尾空格后严格等于大写 `YES` 时，确认按钮才可点击。
- 小写 `yes`、混合大小写、拼写错误、空值、内部含空格均不可提交。
- 允许粘贴；粘贴后仍需满足严格匹配。
- 取消关闭二次确认，不发送请求，保留普通终止弹窗或当前页面状态。

#### 6.1.3 入口与状态

- `running`：列表和详情页的“终止”打开普通终止弹窗，弹窗内提供“强制终止”。
- `terminating`：列表和详情页显示红色“强制终止”，点击直接进入二次确认，不再经过普通终止弹窗。
- `waiting / success / failed / timeout / cancelled`：不展示强制终止。
- target=OP 且其 OP 步骤已 `running`：
  - 允许打开终止弹窗；
  - 普通“确认终止”置灰，并提示“OP 正在运行，请使用强制终止”；
  - 红色“强制终止”可用。
- 强制终止成功后：关闭强制确认弹窗与仍打开的普通弹窗；若在详情发起，退出详情视图；刷新运行列表。
- 强制终止失败：保留当前页面，展示后端错误；列表和详情状态以刷新后的后端数据为准。

#### 6.1.4 前端请求

- 普通终止：继续发送 `POST /api/runs/{runId}/terminate`，不带请求体或 `force:false`。
- 强制终止：发送 `POST /api/runs/{runId}/terminate`，请求体为 `{"force":true}`。
- 前端不得只改按钮文案而不发送 `force`。
- 前端必须处理强制终止专用错误，不得把失败当成功关闭弹窗。

### 6.2 API

接口：`POST /api/runs/{runId}/terminate`

请求体：

```json
{ "force": true }
```

参数口径：

- 省略请求体、空对象、`force:false`：走现有普通终止逻辑。
- `force:true`：走强制终止逻辑。
- `force` 非布尔类型：返回 `400 VALIDATION_ERROR`。
- `runId` 不存在：沿用 `404 RUN_NOT_FOUND`。
- Run 已处于终态：沿用现有终态拒绝口径。
- 成功响应保持 `200 {"ok":true}`，不改变现有调用方的成功解析。

强制终止分支必须在现有 `terminating` 幂等判断之前处理；否则 `force:true` 会被“已有终止意图”直接吞掉，无法升级。

### 6.3 强制终止执行语义

1. 记录强制终止意图，停止该 Run 继续派发新步骤。
2. 将该 Run 下所有 `waiting` step 置为 `cancelled`，防止继续排队执行。
3. 找出该 Run 下所有 `status='running'` 的 step，逐个定位其 OP 进程树/进程组。
4. 对每个在跑 OP 发送 kill，范围是包装脚本及其全部子进程，不只杀执行器直接启动的父进程。
5. 对每个确认退出的 running step，在落库前读取本次结果目录中已经产生的输出：
   - `raw_output` 写入 kill 前的 stdout；
   - `error` 先保留 kill 前的 stderr，非空时在其后换行追加“强制终止”；stderr 为空时 `error='强制终止'`；
   - `exit_code` 不强造，进程被 kill 后没有可靠退出码时保持空；
   - `timed_out=false`；
   - 脚本未正常结束时，不伪造 `outputs`。
6. 将 step 置为 `cancelled` 时同时写入上述 `raw_output`、`error`、`finished_at_ms`、`duration_ms`，不能只写错误而丢掉已产生的输出。
7. 写库成功后，由程序清理本次结果目录；`.main-<execId>-*` 和 `.origin-<execId>-*` 由 `execute` 返回时清理，或由强制终止处理器在写库后按 `execId` 幂等清理。文件不存在视为已清理，清理失败只记日志，不回滚已经完成的取消结果。
8. 当该 Run 下所有原 running step 都已确认退出并完成写库后，Run 落：
   - `status='cancelled'`
   - `terminatedBy='cancelled'`
   - `finished_at_ms`、`duration_ms`
   - `timeoutStepId`、`timeoutOpName` 保持空
9. 强制终止不进入 `terminating` 中间态；API 返回成功时，Run 已经是 `cancelled`。
10. 强制终止必须覆盖 Workflow 的多个并行 running OP，全部 kill，不允许只杀其中一个后继续等其它 OP。
11. 对 target=OP 且 step 已 running 的 Run，`force:true` 绕过现有 `409 RUN_NOT_TERMINABLE`；普通终止仍返回 409。
12. 对 `waiting` Run，`force:true` 等价于立即取消：没有进程可杀，waiting step 置 `cancelled`，Run 落 `cancelled`。
13. 对 `terminating` Run，`force:true` 作为升级：kill 剩余在跑 OP，取消 waiting，Run 落 `cancelled`。

### 6.4 迟到回调与竞态

强制终止落库后，执行器或 Engine 仍可能返回原来的完成结果。必须保证：

- 已置 `cancelled` 的 step 不被迟到的 `success / failed / timeout` 覆盖。
- 已置 `cancelled` 的 Run 不被迟到的 `success / failed / timeout` 覆盖。
- 迟到的完成回调不得清空或覆盖 `error` 中已保留的 stderr 与“强制终止”，也不得清空已回写的 `raw_output`。
- 强制终止成功后，Engine 不得继续派发该 Run 的后继节点。
- 强制终止的 Run 不再计入 `running / terminating` 并发名额。

### 6.5 失败处理

按“失败即报错，不假收敛”：

- 进程已经退出：视为 kill 成功。
- 任一真实 kill 失败（权限不足、进程仍存活、无法确认退出等）：
  - 返回专用错误 `FORCE_TERMINATE_FAILED`，建议 HTTP 409；响应中带失败 step 列表与原因；
  - Run 不落 `cancelled`；
  - 已成功 kill 的 step 可以先落 `cancelled`，同时回写已产生的 stdout/stderr，并在 stderr 后追加“强制终止”；写库成功后清理该 step 的结果目录，`.main-*` / `.origin-*` 由 `execute` 返回时或强制终止处理器按 `execId` 幂等清理；
  - 失败 step 保持 `running`；其 stdout/stderr 与结果目录必须保留，强制终止流程不清理其 `.main-*` / `.origin-*`，executor 正常返回时仍按自身路径清理；
  - waiting step 已经取消，不恢复；
  - 仍有存活的 running step 时，target=Workflow 的 Run 保持 `terminating`，target=OP 的 Run 保持 `running`；
  - 用户可以再次发起强制终止，只处理仍存活的进程。
- 不允许“kill 失败但 Run 显示 cancelled”的假收敛。
- 只有全部 running step 确认退出后，才允许 Run 落 `cancelled`。

### 6.6 服务重启自动终止

为覆盖“服务重启后已有 OP 无法继续运行”的场景，新增在跑进程标识持久化与启动恢复：

1. OP 启动时，持久化足以识别进程的信息：至少 PID、进程组/进程树标识、进程启动标识（启动时间或等价 token），用于防止 PID 复用误杀。
2. 服务启动时，在开始调度前读取上次遗留的进程注册：
   - 先校验进程身份，确认是本应用上次启动的 OP；
   - 对仍存活且身份可验证的进程树发送 kill；
   - 对已经不存在、身份无法验证或 kill 失败的进程，不阻塞启动，记录日志。
3. 将所有上次遗留的 `running`、`terminating` Run 自动收敛为：
   - `status='cancelled'`
   - `terminatedBy='cancelled'`
   - `finished_at_ms`、`duration_ms`
   - 原 `running` step 的 `error='服务重启自动终止'`
   - 原 `waiting` step 的 `error` 不写
4. 遗留的 `waiting` Run 不自动取消，仍按正常队列参与调度。
5. 启动恢复不得因为单个进程无法识别或 kill 失败而中断服务启动。
6. 启动恢复与手工强制终止的差异：
   - 手工强杀要求“失败即报错，不假收敛”；
   - 重启恢复的目标是解除队列阻塞，无法确认进程时必须收敛记录并记录日志，不允许继续保留 `running` / `terminating`。
7. 本次启动自动终止不读取结果目录回写部分输出，也不扫描 workspace 清理 `.main-*` / `.origin-*`；该能力先由手工强制终止路径落地，启动扫描作为后续优化。

## 7. 数据与兼容性

- 不新增 Run 状态或 `terminatedBy` 枚举。
- 手工强杀审计复用 `step_records.error`：被 kill 前已有 stderr 时，值为 `stderr + "\n强制终止"`；没有 stderr 时为“强制终止”。
- 手工强杀的部分输出复用 `step_records.raw_output`：写入 kill 前 stdout；不需要新增字段。
- 重启自动终止审计复用 `step_records.error`，值为“服务重启自动终止”。
- `.main-*` / `.origin-*` 仍留在 workspace，仅由程序在正常结束或强制终止确认退出后删除；本次不新增启动扫描。
- 进程标识需要持久化；承载方式由设计阶段确定，优先考虑运行目录下的进程注册文件，避免不必要的数据库迁移。若最终选择数据库字段，则需补充迁移与兼容处理。
- `force` 为可选参数，默认 `false`；现有普通终止调用方不需要改动。
- 现有 `POST /api/runs/{runId}/terminate` 的成功响应结构保持 `{"ok":true}`。
- 既有文档 `proposal-02-后端crud-05运行历史.md` 的终止接口与终止逻辑、`proposal-01-界面设计.md` 的运行历史操作列与终止确认弹窗，需在后续设计阶段同步更新。
- `docs/SUMMARY.md` 需追加本需求索引。

## 8. 约束

- 单机 daemon、单实例运行；启动恢复按“上一次进程遗留”处理。
- Windows 与 Linux 都必须支持进程树/进程组终止：
  - Windows 需覆盖包装脚本派生的子进程；
  - Linux 需按进程组处理，避免只杀父进程留下孙进程。
- 强制终止 API 同步等待进程确认退出，但等待必须有界；不能无限阻塞请求。
- 强制终止不能只改数据库状态而放任进程继续运行。
- 新增/修改函数继续遵守单函数不超过 120 行的项目约束。
- `.md` / `.rs` / `.py` 使用 UTF-8 无 BOM + LF；`.ps1` / `.bat` 使用 CRLF，`.ps1` 带 BOM。
- 不引入前端构建链，只改 `resource/ui/` 下的静态 HTML / JS。
- 完成修改后不自行 `git add`、`git commit`、`git push`，必须等用户明确授权。

## 9. 验收标准

1. 运行中 Run 的终止弹窗底部为 `[强制终止] ... [确认终止] [取消]`，强制终止在左、确认终止和取消在右。
2. 点击“强制终止”打开二次确认；输入非严格大写 `YES` 时确认按钮不可点击；输入严格 `YES` 后可提交。
3. 二次确认取消后不发送请求，原页面状态不变。
4. 普通终止请求不带 `force` 或 `force:false`，行为与当前完全一致。
5. target=OP 且 step 已 running：普通终止仍返回 `409 RUN_NOT_TERMINABLE`；`force:true` 成功 kill 进程，step 和 Run 都落 `cancelled`。
6. 被手工强杀的 running step：`raw_output` 保留 kill 前 stdout；`error` 保留 kill 前 stderr 并在末尾追加“强制终止”，无 stderr 时 `error='强制终止'`；同 Run 被取消的 waiting step `error` 为空。
7. 强制终止后 Run 为 `status='cancelled'`、`terminatedBy='cancelled'`，且没有经过 `terminating`。
8. Workflow 存在多个并行 running OP 时，强制终止全部 kill；waiting 步骤全部取消；Run 立即 `cancelled`。
9. Run 处于 `terminating` 时，`force:true` 可以升级，不被现有幂等 200 拦截；升级后 kill 剩余 OP 并落 `cancelled`。
10. 任一进程真实 kill 失败时，接口返回 `FORCE_TERMINATE_FAILED`，Run 不落 `cancelled`；已 kill 的 step 可落 `cancelled`，剩余 running step 仍可再次强制终止。
11. 强制终止成功后，执行器/Engine 的迟到完成结果不会把 step 或 Run 改回 `success / failed / timeout`，也不会清空已回写的 `raw_output` 或覆盖 `error` 中的部分 stderr 与“强制终止”。
12. 强制终止后该 Run 不再计入 `running / terminating` 并发数量，后续 waiting Run 可以正常调度。
13. 服务重启后，上次遗留的 `running` / `terminating` Run 全部自动落 `cancelled`；原 running step 的 `error='服务重启自动终止'`；waiting step 不写 error。
14. 服务重启后，上次遗留的 `waiting` Run 不被自动取消，仍可正常调度。
15. 重启恢复先校验进程身份，不因 PID 复用误杀无关进程；身份无法验证时只收敛记录并记录日志。
16. Windows 与 Linux 均验证进程树/进程组 kill；包装脚本派生的子进程不残留。
17. 运行历史列表、Workflow 执行详情、OP 执行详情三处的按钮显隐和状态展示一致，不出现普通终止与强制终止同时可用的矛盾状态。
18. 既有普通终止、重跑、重试、can-retry 用例全部回归通过。
19. 强制终止前已经输出过内容的 running step，终止后仍能在步骤结果中看到这些内容：stdout 在 `raw_output`，stderr 在 `error` 前部，`error` 末尾为“强制终止”。
20. 强制终止成功返回时，本次执行的 `.main-*` / `.origin-*` 已删除；结果目录在输出写库成功后清理。kill 失败且仍 running 的 step 结果目录与输出保留，`.main/.origin` 不由强制终止流程提前删除。
21. 正常执行和普通终止不改变脚本工作目录与 `.main-*` / `.origin-*` 的位置；服务启动不扫描 workspace 历史残留（本次范围外）。

## 10. 风险与取舍

1. **进程树终止的跨平台差异**：Windows 与 Linux 的进程组、子进程回收方式不同，需要分别实现和验证；只杀父进程会留下孙进程。
2. **PID 复用误杀**：启动恢复不能只凭 PID 杀进程，必须校验进程启动标识；无法验证时宁可只收敛数据库并记录日志。
3. **部分 kill 失败会产生中间状态**：部分 step 已 `cancelled`、Run 仍未收敛。按“可重试”处理，不为了界面好看而假收敛。
4. **同步等待退出的延迟**：API 需要等待进程确认退出，等待必须有界；超时按 kill 失败处理，不能提前返回成功。
5. **无 running step 的强制终止没有 step 审计差异**：若 Run 只有 waiting 步骤，强制终止与普通终止都只落 `cancelled`，step `error` 为空；这是“只给被 kill 的 running step 写审计”的直接结果。
6. **部分输出可能不完整**：强制终止读取的是 kill 前已 flush 到结果目录的内容，进程缓冲区里尚未落盘的最后一段可能丢失；这是可接受的取舍，不能用伪造输出补齐。
7. **清理失败不回滚取消**：`.main-*` / `.origin-*` 删除失败只记日志，step/Run 仍保持 `cancelled`；残留文件可人工清理，后续版本再补启动扫描。
8. **启动恢复会改变历史遗留记录**：升级后首次启动会把上次遗留的 `running` / `terminating` 自动收敛，属于预期行为，但需要在发布说明中明确。
9. **既有文档口径需要同步**：现有文档明确“用户终止不使用 WorkerHandle.abort”“Workflow 不 kill 在跑 OP”，本次新增 force 分支后必须同步修订，避免设计与实现冲突。

## 11. 待确认项

无阻塞性待确认项。以下由设计阶段定稿：

- 进程标识持久化的具体承载方式：运行目录注册文件或数据库字段。
- Windows / Linux 的具体 kill 实现与有界等待时长。
- `FORCE_TERMINATE_FAILED` 的最终 HTTP 状态码与响应字段。
- 启动恢复日志的字段与级别。

## 补充（2026-12-09）

本节为增量索引；新增内容已并入前文对应章节，不重复正文。

- [新增] 目标 7：强制终止保留 kill 前已经产生的 stdout/stderr，`raw_output` 与 `error` 分别承接 stdout/stderr，末尾追加“强制终止”；见 6.3、7、验收 19。
- [新增] 目标 8：强制终止确认退出后由程序清理本次执行在 workspace 的 `.main-*` / `.origin-*`；不移动文件、不依赖脚本自身清理；见 6.3、6.5、7、验收 20、21。
- [新增] Engine 在 `force_pending` 或 `finish_step=0` 时不提前清理结果目录，避免与读取部分输出竞态；见 6.4。
- [新增] 启动恢复不读取结果目录、不回写部分输出，也不扫描 workspace；启动扫描列为后续优化；见 6.6、验收 21。
- [新增] `ensure_result_dir` 早退不得遗留 `.origin`；见 4.2、6.3、验收 20。
- [新增] 风险 6/7：部分输出可能因进程缓冲区未落盘而不完整；清理失败只记日志、不回滚取消。

待确认：无。
