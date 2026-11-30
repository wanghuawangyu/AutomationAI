# UT-job：job 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/job.rs` |
| 模块路径 | `crate::repo::job` |
| 测试文件 | `src/tests/repo/job.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/job.rs"] mod tests;` |
| 用例数 | 0 |

## 2. 被测范围

jobs 表 CRUD 为薄 SQL 封装，由 tests/ui/test_job.py 集成覆盖。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
无（见 §7）

## 5. 用例明细

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
无

## 7. 未覆盖项与风险

- jobs 表 CRUD 为薄 SQL 封装，由 tests/ui/test_job.py 集成覆盖。

本模块用例数为 0。

## 8. 运行方式

```bash
cargo test crate::repo::job::tests
cargo test
```
