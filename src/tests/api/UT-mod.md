# UT-mod：mod 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/mod.rs` |
| 模块路径 | `crate::api::mod` |
| 测试文件 | `src/tests/api/mod.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/mod.rs"] mod tests;` |
| 用例数 | 0 |

## 2. 被测范围

API 层入口：模块声明、Resp 类型别名、路由表 build_router（全部路由与 handlers 一一对应）。

## 3. 依赖与环境

- 测试依赖：std + serde_json（serde_json 经 super::* 传入）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
无（路由表无内省接口）

## 5. 用例明细

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
无

## 7. 未覆盖项与风险

- build_router：需 Arc<App> 全量构造，axum Router 无内省 API；路由正确性由集成用例（每个 API 端点均被调用）间接全覆盖。
- 风险：新增路由若忘记注册，集成用例会因 404 暴露。

## 8. 运行方式

```bash
cargo test api::mod::tests
cargo test
```
