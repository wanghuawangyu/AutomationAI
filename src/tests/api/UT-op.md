# UT-op：op 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/op.rs` |
| 模块路径 | `crate::api::op` |
| 测试文件 | `src/tests/api/op.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/op.rs"] mod tests;` |
| 用例数 | 0 |

## 2. 被测范围

op CRUD/execute/import/export 处理器依赖 Arc<App> 与 DB；共享纯函数已移入 utils（见 UT-api/utils.md），行为由 test_op.py/test_exec.py 覆盖。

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

- op CRUD/execute/import/export 处理器依赖 Arc<App> 与 DB；共享纯函数已移入 utils（见 UT-api/utils.md），行为由 test_op.py/test_exec.py 覆盖。

本模块用例数为 0。

## 8. 运行方式

```bash
cargo test api::op::tests
cargo test
```
