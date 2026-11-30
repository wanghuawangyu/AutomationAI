# UT-job：job 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/job.rs` |
| 模块路径 | `crate::api::job` |
| 测试文件 | `src/tests/api/job.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/job.rs"] mod tests;` |
| 用例数 | 0 |

## 2. 被测范围

job CRUD/run/import/export 处理器依赖 Arc<App> 与 DB；由 tests/ui/test_job.py、test_x5.py 覆盖。

## 3. 依赖与环境

- 测试依赖：std + serde_json（serde_json 经 super::* 传入）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
无

## 5. 用例明细

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
无

## 7. 未覆盖项与风险

- job CRUD/run/import/export 处理器依赖 Arc<App> 与 DB；由 tests/ui/test_job.py、test_x5.py 覆盖。

本模块用例数为 0。

## 8. 运行方式

```bash
cargo test api::job::tests
cargo test
```
