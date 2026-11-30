# UT-migrate：migrate 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/migrate.rs` |
| 模块路径 | `crate::repo::migrate` |
| 测试文件 | `src/tests/repo/migrate.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/migrate.rs"] mod tests;` |
| 用例数 | 2 |

## 2. 被测范围

存量库迁移：启动时对 ops/workflows 补 workspace 列（ALTER TABLE ADD COLUMN），保证老库可直接升级。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `ensure_column` | `fn(&Connection, table, column, ddl)` | pub | `ut_001` ~ `ut_002` |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/migrate.rs` 中的 `fn` 一一对应。

### ut_001_ensure_column_adds_missing_column_with_default

- 测试目标：缺列 ALTER 补列 + DEFAULT，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：old_shape_db + ensure_column
        - 期望：workspace = ''

### ut_002_ensure_column_idempotent_and_preserves_values

- 测试目标：重复迁移幂等，状态/不变量
- 前置：无
- 步骤：
    1. 调用/构造：补列→改值→再补列
        - 期望：值不变

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `ensure_column` | 补列 + DEFAULT、幂等保值 | `ut_001` ~ `ut_002` | 已覆盖 |

## 7. 未覆盖项与风险

- 风险：迁移仅在 main.rs 启动时对 ops/workflows 调用；后续新增列需同步在此登记。

## 8. 运行方式

```bash
cargo test crate::repo::migrate::tests
cargo test
```
