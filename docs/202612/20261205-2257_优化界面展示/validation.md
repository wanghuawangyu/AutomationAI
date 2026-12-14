# 优化界面展示 —— 增量文档校验

- 需求目录：`docs/202612/20261205-2257_优化界面展示/`
- 校验日期：2026-12-11
- 校验范围：补充 1「OP 编辑区正文固定高度」、补充 2「脚本换行兼容 CRLF/LF」，以及 `tasks.md` T17/T18、`use-case.md` UC-14/UC-15、`test-case.md` TC-OPD-015～TC-OPD-020。

## 补充（2026-12-11）

### 1. 五维校验

| 维度 | 结论 | 说明 |
|---|---|---|
| 完整性 | 通过 | 两个新增点均在 `proposal`、`design`、`tasks`、`use-case`、`test-case` 有落点 |
| 一致性 | 通过 | 540px 只用于 OP 编辑区；执行详情正文仍为 280px；CRLF/LF 展示口径一致 |
| 无矛盾 | 通过 | 未覆盖既有 T13、UC-11、TC-OPD-008 的 280px 结论，补充节明确限定范围 |
| 无越界 | 通过 | 未新增后端接口、数据库字段、前端构建步骤或外部依赖 |
| 不倒退 | 通过 | 既有输出区 420、正文 280、折叠、起止时间等结论保持原样 |

### 2. 逐条追溯

| 新增点 | proposal | design | tasks | use-case | test-case |
|---|---|---|---|---|---|
| OP 编辑区固定 540px、超出内部滚动、禁用纵向拖拽 | 补充 1 | 补充 1 | T17 | UC-14 | TC-OPD-015、TC-OPD-016 |
| OP 列表详情正文 CRLF/LF 均换行 | 补充 2 | 补充 2 | T18 | UC-15 | TC-OPD-017、TC-OPD-018 |
| OP 执行详情正文 CRLF/LF 均换行 | 补充 2 | 补充 2 | T18 | UC-15 | TC-OPD-019 |
| 切换执行历史同步正文快照 | 补充 2 | 补充 2 | T18 | UC-15 | TC-OPD-020 |
| “查看 vX 定义”脚本文本归一化 | 补充 2 | 补充 2 | T18 | UC-15 | 由 TC-OPD-019 的同一归一化函数覆盖 |

### 3. 校验中修复

- `tasks.md` 的补充节初次写入时落在里程碑表之后、任务粒度约定之前，已移动到文末，原文未改。
- `use-case.md` 补充 UC-15 时补入“执行历史切换正文同步”，与 `proposal.md` 补充 2 对齐。
- `test-case.md` 补充节使用 TC-OPD-015～TC-OPD-020，接续既有 TC-OPD-014，不重编号。

### 4. 未决与风险

- 无阻塞性未决项。
- 风险：`textarea` 固定 540px 后，超长脚本只能区内滚动，页面整体高度不再随脚本增长；这是本次明确要的行为。
- 风险：换行归一化只在展示层执行，数据库仍保留原始 CRLF/LF；不影响导出、执行和接口契约。

### 5. 实现与回归验证（2026-12-11）

| 项 | 命令/方法 | 结果 |
|---|---|---|
| 新增 UI 用例 | `C:\develop\Python312\python.exe -m pytest tests/ui/test_op_content_increment.py -q` | 3 passed |
| OP 管理页回归 | `pytest tests/ui/test_op.py tests/ui/test_history.py -q` | 16 passed |
| OP 执行详情回归 | `pytest tests/ui/test_exec.py -q` | 12 passed |
| 空白与换行检查 | `git diff --check` + 逐文件 LF/CRLF 统计 | 通过；改动文件均为 LF |
| 后端单测 | 未执行 | 本次仅改前端展示与 UI 测试，未改 Rust 代码、接口或数据库 |

### 6. 代码审查结论

- 阻断项：无。
- 建议项：无。
- 通过项：T17/T18 均有文档落点；固定高度、CRLF/LF 换行、执行历史正文同步均有自动化覆盖；未引入外部依赖或后端契约变更。

### 7. 增量 2：Workflow 画布高度（文档校验）

- 校验范围：`proposal.md` 补充 4/5/6、`design.md` 补充 4/5/6、`tasks.md` T19/T20/T21、`use-case.md` UC-16/UC-17、`test-case.md` TC-WFC-013～TC-WFC-017 与 TC-EXEC-001～TC-EXEC-004。
- 对应需求：列表行内查看画布固定 `480px`、外层动态高度；执行详情画布随节点高度增长，修复高节点裁切。

#### 7.1 五维校验

| 维度 | 结论 | 说明 |
|---|---|---|
| 完整性 | 通过 | 两个新增点均在 `proposal`、`design`、`tasks`、`use-case`、`test-case` 有落点 |
| 一致性 | 通过 | 列表行内查看统一为 `480px` 可视区；执行详情统一为 `max(400, maxY + NODE_H + 24)`；两者不混用 |
| 无矛盾 | 通过 | 旧 T15、UC-13、TC-WFC-003/004/005 的 `400px` 原文保留，补充节明确其为历史口径，本次以新口径为准 |
| 无越界 | 通过 | 未改编辑界面 600/832、未改横向滚动、未改右侧面板、未新增后端接口或依赖 |
| 不倒退 | 通过 | OP 编辑区 540px、OP 正文 280px、执行详情正文 CRLF/LF、输出区 420px 等既有结论保持原样 |

#### 7.2 逐条追溯

| 新增点 | proposal | design | tasks | use-case | test-case |
|---|---|---|---|---|---|
| 列表行内查看画布可视区 480px、外层动态高度 | 补充 4 | 补充 4 | T19 | UC-16 | TC-WFC-013、TC-WFC-014、TC-WFC-017 |
| 列表行内查看高节点内部纵向滚动 | 补充 4 | 补充 4 | T19 | UC-16 | TC-WFC-015、TC-WFC-016 |
| 执行详情画布按节点最大 y 增长 | 补充 5 | 补充 5 | T20 | UC-17 | TC-EXEC-001、TC-EXEC-003 |
| 执行详情参数区不挤压画布 | 补充 5 | 补充 5 | T20 | UC-17 | TC-EXEC-002 |
| 横向滚动、右侧面板、编辑页不回退 | 补充 6 | 补充 6 | T19、T20、T21 | UC-16、UC-17 | TC-WFC-016、TC-EXEC-004 |

#### 7.3 校验中修复

- `use-case.md` 在 UC-16 增加“取代 UC-13 第 5 条历史 400px 口径”的说明，避免新旧场景冲突。
- `design.md` 补充 4 增加“取代 §4.6 历史 400px 口径”的说明，保留原文不覆盖。
- `test-case.md` 在补充表后增加旧 TC-WFC-003/004/005 与新 480px 用例的关系说明。
- `tasks.md` T19 明确 T15 第 3 条 400px 为历史记录，避免实现时误按旧判据。

#### 7.4 未决与风险

- 无阻塞性未决项。
- 风险：执行详情大图会让页面整体变高，这是本次明确选择的行为，不新增内部纵向滚动条。
- 风险：旧文档仍保留 400px 文本，后续检索时可能误读；已在提案、设计、用例、测试任务和测试用例五处标注历史口径。
- 文档校验时 T19/T20/T21 尚未开始，代码与自动化测试未改动；实现与回归结论见 8。

### 8. 增量 2：实现、审查与回归

#### 8.1 实现清单

| 文件 | 改动 |
|---|---|
| `resource/ui/workflow.html` | `.detail-canvas` 改为自适应高度；`.dc-body` 固定 `480px`；`dcCanvasSize()` 下限改为 `480` |
| `resource/ui/index.html` | `layoutExecNodes()` 增加 `maxY` 和 `height`；`renderExecCanvas()` 传入 `height` |
| `tests/ui/test_workflow.py` | 更新 400px 断言；新增 15 组参数不挤压画布用例 |
| `tests/ui/test_exec.py` | 新增执行详情高节点与参数区不挤压画布用例 |

#### 8.2 实测结果

| 场景 | 结果 |
|---|---|
| 列表行内查看，2 组入参/出参 | `.dc-body=480`，参数区 `136`，卡片 `618` |
| 列表行内查看，5 组入参/出参 | `.dc-body=480`，参数区 `211`，卡片 `693` |
| 列表行内查看，15 组入参/出参 | `.dc-body=480`，参数区 `461`，卡片 `943` |
| 执行详情，End 节点 `y=700` | 画布 `770`，`.exec-dag-scroll` 可视高度 `770`、`scrollHeight=770`，End 节点完整可见 |

#### 8.3 回归命令与结果

| 项 | 命令 | 结果 |
|---|---|---|
| 新增/调整用例 | `pytest tests/ui/test_workflow.py::test_tc_w4_workflow_canvas_op_title_and_dynamic_size tests/ui/test_workflow.py::test_tc_w4d_workflow_detail_dense_params_keep_canvas -q` | 2 passed |
| 执行详情新增用例 | `pytest tests/ui/test_exec.py::test_tc_x5_workflow_exec_detail_high_node_not_clipped -q` | 1 passed |
| Workflow + 执行详情全量 | `pytest tests/ui/test_workflow.py tests/ui/test_exec.py -q` | 21 passed |
| 执行历史回归 | `pytest tests/ui/test_history.py -q` | 11 passed；结束时出现一次测试进程 `Popen.__del__` 的 `WinError 6` 清理告警，不影响用例结果 |
| 空白检查 | `git diff --check` | 通过 |
| 换行检查 | 六份需求文档逐个检查 | 通过，均为 LF |

#### 8.4 代码审查结论

- 阻断项：无。
- 建议项：无。
- 通过项：列表行内查看的 480px 可视区与卡片自适应高度均已落地；执行详情画布高度按节点边界计算，高节点不再被裁切；参数区与画布解耦；编辑页 600/832、横向滚动、右侧面板行为未变。
- 覆盖缺口：未执行 `cargo test` 和 `tests/ui` 全量；本次只改前端静态页面与 UI 测试，已覆盖 `test_workflow.py`、`test_exec.py`、`test_history.py`。

#### 8.5 最终结论

- 本次增量 T19/T20/T21 全部完成。
- 文档、代码、测试口径一致；旧 400px 口径已明确标注为历史记录。
- 无阻塞性未决项。

## 9. 增量 3：实现、审查与回归（2026-12-14）

### 9.1 实现清单

- `resource/ui/workflow.html`：绑定下拉改读草稿（`draftWfInputNames`）、增删改联动（`syncOnWfInputChange`/`onWfInputRowInput`）、保存清洗悬空绑定（`doSave`）、切换绑定带入首个入参（`setBindingKind`）。
- `resource/ui/op.html`：正文限高容器 `.detail-content-scroll`（480px）与复制按钮。
- `resource/ui/index.html`：执行详情正文/输出复制按钮；`renderOpActionButtons` 共用（终态清除终止按钮，详见 20261208-1314 修订）。
- `resource/ui/api.js`：`copyTextToClipboard` / `copyFromWrap` 共享剪贴板实现。
- 测试：`test_workflow.py`（TC-W5/W6）、`test_op.py`（TC-O3）、`test_clipboard.py`（TC-CP1/2/3）、`test_runs.py`（TC-R4，见 20261211-1751）、`test_exec.py`（TC-X6，见 20261208-1314）。

### 9.2 文档校验

| 项 | 结果 |
|---|---|
| proposal 补充 7 ↔ design 补充 7 ↔ tasks T22-T26 ↔ test-case 增量 3 ↔ use-case UC-18 追溯链 | 一致 |
| 补充 6 边界句与增量 3 的关系 | 已在补充 7 [边界] 显式声明为增量 2 口径 |
| 用例编号冲突 | TC-EDIT/TC-COPY/TC-OPD-021 均为新增编号，无冲突 |

### 9.3 回归记录

| 项 | 命令 | 结果 |
|---|---|---|
| 编辑器绑定 | `pytest tests/ui/test_workflow.py tests/ui/test_exec.py tests/ui/test_runs.py -q` | 30 passed |
| OP 管理 | `pytest tests/ui/test_op.py tests/ui/test_op_content_increment.py -q` | 9 passed |
| 详情/终止 | `pytest tests/ui/test_exec.py tests/ui/test_runs.py tests/ui/test_history.py tests/ui/test_force_terminate.py -q` | 45 passed |
| 剪贴板 | `pytest tests/ui/test_clipboard.py -q` | 3 passed |

### 9.4 结论

- 增量 3（T22-T26）全部完成；编辑器绑定同步、切换持久化、正文限高 480px、复制按钮均已落地并有自动化用例锁定。
- 已知平台行为：Windows 剪贴板 CRLF 规范化为浏览器层，已在 proposal/design 显式声明。
- 无阻塞性未决项。
