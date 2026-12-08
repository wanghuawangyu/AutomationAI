# UT-workflow：workflow 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/workflow.rs` |
| 模块路径 | `crate::api::workflow` |
| 测试文件 | `src/tests/api/workflow.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/workflow.rs"] mod tests;` |
| 用例数 | 2 |

## 2. 被测范围

Workflow API（CRUD/validate/execute/import/export/needs-update）。纯函数层为 DAG 可达性判定；其余处理器需 App/DB。

## 3. 依赖与环境

- 测试依赖：std + serde_json（serde_json 经 super::* 传入）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `reachable` | `fn(&str, &HashMap<String,Vec<String>>) -> HashSet<String>` | 私有 | `ut_001` ~ `ut_002` |
| I-2 | `remap_node_ids` / 各 handler | 业务/HTTP | 私有/pub | 集成覆盖 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/api/workflow.rs` 中的 `fn` 一一对应。

### ut_001_reachable_chain_cycle_and_empty_root
- 测试目标：可达性：链式/环/空 root，边界
- 前置：无
- 步骤：
    1. 调用/构造：s→a→b→a、a→end
        - 期望：四点可达；空 root 空集

### ut_002_reachable_reverse_graph_excludes_unrelated
- 测试目标：反向图孤立子图排除，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：end←b←a 与 x→y
        - 期望：不含 x/y

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `reachable` | 链式/环/空 root/反向排除 | `ut_001` ~ `ut_002` | 已覆盖 |
| 其余 | - | - | 集成覆盖（test_workflow.py/test_exec.py） |

## 7. 未覆盖项与风险

- remap_node_ids（导入/复制时的节点 ID 重映射）需 DB 查询现有节点，由 tests/ui 导入用例覆盖。

## 8. 运行方式

```bash
cargo test api::workflow::tests
cargo test
```
