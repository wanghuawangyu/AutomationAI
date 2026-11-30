# UT-workspace：workspace 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/workspace.rs` |
| 模块路径 | `crate::repo::workspace` |
| 测试文件 | `src/tests/repo/workspace.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/workspace.rs"] mod tests;` |
| 用例数 | 2 |

## 2. 被测范围

job_runs.workspace 派生查询（D6 定稿）：最近使用的工作区枚举，供前端下拉复用。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `workspaces` | `fn(&Connection, limit, keyword) -> Vec<String>` | pub | `ut_001` ~ `ut_002` |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/workspace.rs` 中的 `fn` 一一对应。

### ut_001_workspaces_dedup_recent_order_excludes_empty
- 测试目标：workspaces 去重倒序排除空，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：4 行（含重复/空）
        - 期望：['/w-a','/w-b']

### ut_002_workspaces_keyword_and_limit
- 测试目标：keyword 过滤 + limit，边界
- 前置：无
- 步骤：
    1. 调用/构造：keyword/limit
        - 期望：过滤与截断

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `workspaces` | 去重/倒序/排除空/过滤/limit | `ut_001` ~ `ut_002` | 已覆盖 |

## 7. 未覆盖项与风险

- 无显著未覆盖项。

## 8. 运行方式

```bash
cargo test crate::repo::workspace::tests
cargo test
```
