# UT-op：op 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/op.rs` |
| 模块路径 | `crate::repo::op` |
| 测试文件 | `src/tests/repo/op.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/op.rs"] mod tests;` |
| 用例数 | 1 |

## 2. 被测范围

ops 表：OP 定义（最小执行单元）的行结构映射与 CRUD。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `insert_op` | `fn(&Connection, &Value, id, version, now)` | pub | `ut_001` ~ `ut_001` |
| I-2 | `op_by_id` / `op_by_name` / `op_json` / `list_ops` | CRUD | pub | 由集成用例覆盖 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/op.rs` 中的 `fn` 一一对应。

### ut_001_insert_op_defaults_workspace_to_empty
- 测试目标：insert_op 缺省 workspace，边界
- 前置：无
- 步骤：
    1. 调用/构造：body 无 workspace
        - 期望：落库空串

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `insert_op` | workspace 缺省空串 | `ut_001` ~ `ut_001` | 已覆盖 |
| 其余 CRUD | — | — | 集成覆盖（test_op.py） |

## 7. 未覆盖项与风险

- 其余 CRUD 为薄 SQL 封装，由 tests/ui/test_op.py 全量覆盖。

## 8. 运行方式

```bash
cargo test crate::repo::op::tests
cargo test
```
