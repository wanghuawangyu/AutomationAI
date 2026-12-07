# UT-workflow：workflow 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/workflow.rs` |
| 模块路径 | `crate::repo::workflow` |
| 测试文件 | `src/tests/repo/workflow.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/workflow.rs"] mod tests;` |
| 用例数 | 1 |

## 2. 被测范围

workflows / workflow_nodes 表：Workflow DAG 定义、节点映射、needsUpdate 计算。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `insert_workflow` | `fn(&Connection, &Value, id, version, now)` | pub | `ut_001` ~ `ut_001` |
| I-2 | `workflow_json` / `wf_by_id` / `node_json` / `outdated_nodes` | CRUD | pub | 集成覆盖 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/workflow.rs` 中的 `fn` 一一对应。

### ut_001_insert_workflow_persists_workspace
- 测试目标：insert_workflow 落库 workspace，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：带 /wf-ws
        - 期望：读回一致

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `insert_workflow` | workspace 落库 | `ut_001` ~ `ut_001` | 已覆盖 |
| 其余 CRUD/needsUpdate | — | — | 集成覆盖（test_workflow.py） |

## 7. 未覆盖项与风险

- 其余 CRUD 与 needsUpdate 由 tests/ui/test_workflow.py、test_exec.py 覆盖。

## 8. 运行方式

```bash
cargo test crate::repo::workflow::tests
cargo test
```

## 补充（2026-12-07）：删除引用完整性

| 被测项 | 签名 | 用例 |
|---|---|---|
| `delete_workflow` | `fn(&Connection, id) -> Result<(), DeleteError>` | `ut_002` ~ `ut_003` |

### ut_002_delete_workflow_blocked_by_job_target
- 目标：Job.target(kind=workflow) 引用 Workflow 时拒绝删除
- 期望：`DeleteError::Referenced`，消息含 Job 名称；Workflow 仍存在，节点未级联清理

### ut_003_delete_workflow_allows_unreferenced_and_cascades_nodes
- 目标：无引用时正常删除并级联清理节点
- 期望：Workflow 与 `workflow_nodes` 均不存在

运行：`cargo test delete_workflow`。
