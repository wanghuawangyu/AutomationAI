# UT-utils：utils 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/utils.rs` |
| 模块路径 | `crate::api::utils` |
| 测试文件 | `src/tests/api/utils.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/utils.rs"] mod tests;` |
| 用例数 | 9 |

## 2. 被测范围

API 层公共工具：响应构造（ok/err）、DB 访问（db）、通用校验（name_errs/valid_type/waiting_full/write_out_file），以及被 op/workflow 共用的业务辅助（resolve_workspace / client_binding_errors / missing_required）。

## 3. 依赖与环境

- 测试依赖：std + serde_json（serde_json 经 super::* 传入）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `resolve_workspace` | `fn(Option<&str>, &str) -> Option<String>` | pub(crate) | `ut_001` ~ `ut_009` |
| I-2 | `client_binding_errors` | `fn(&Value, &dyn Fn(&str)->bool) -> Vec<String>` | pub(crate) | `ut_001` ~ `ut_009` |
| I-3 | `missing_required` | `fn(&Value, &Value) -> Vec<String>` | pub(crate) | `ut_001` ~ `ut_009` |
| I-4 | `ok`/`err`/`db`/`name_errs`/`valid_type`/`waiting_full`/`write_out_file` | 通用工具 | pub | 随 handler 集成用例生效 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/api/utils.rs` 中的 `fn` 一一对应。

### ut_001_resolve_workspace_body_takes_priority

- 测试目标：workspace 请求值优先，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：Some('/body'), '/def'
        - 期望：Some('/body')

### ut_002_resolve_workspace_falls_back_to_definition

- 测试目标：未传/空白回退定义值，边界
- 前置：无
- 步骤：
    1. 调用/构造：(None,'/def') 与 (Some('   '),'/def')
        - 期望：回退 '/def'

### ut_003_resolve_workspace_both_empty_is_none

- 测试目标：皆空 → None，异常
- 前置：无
- 步骤：
    1. 调用/构造：(None,'') 与 (Some(''),'')
        - 期望：None（execute 层转 400）

### ut_004_resolve_workspace_trims_effective_value

- 测试目标：生效值 trim，边界
- 前置：无
- 步骤：
    1. 调用/构造：两侧带空白
        - 期望：'/w'、'/d'

### ut_005_client_binding_errors_reports_missing_and_unknown

- 测试目标：Client 绑定缺失/不存在分别提示，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：3 op 节点（未绑/坏 id/好 id）
        - 期望：2 条错误，各含 label

### ut_006_client_binding_errors_passes_when_all_bound

- 测试目标：全绑定 → 通过，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：全部 clientId 存在
        - 期望：空 Vec

### ut_007_client_binding_errors_empty_nodes_ok

- 测试目标：空 nodes → 通过，边界
- 前置：无
- 步骤：
    1. 调用/构造：Null / []
        - 期望：空 Vec

### ut_008_missing_required_lists_unfilled_required_params
- 测试目标：必填入参缺失清单，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：4 参数定义 + 部分 inputs
        - 期望：仅缺 a、d

### ut_009_missing_required_empty_or_malformed_defs_pass
- 测试目标：空/畸形定义 → 不报缺，边界
- 前置：无
- 步骤：
    1. 调用/构造：Null / []
        - 期望：空 Vec

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `resolve_workspace` | 优先级/回退/皆空/trim | `ut_001` ~ `ut_009` | 已覆盖 |
| `client_binding_errors` | 缺失/未知/通过/空集 | `ut_001` ~ `ut_009` | 已覆盖 |
| `missing_required` | 缺清单/有默认豁免/畸形定义 | `ut_001` ~ `ut_009` | 已覆盖 |
| 其余工具 | - | - | 集成覆盖 |

## 7. 未覆盖项与风险

- `ok`/`err`/`db`/`waiting_full`/`write_out_file` 为薄封装（包装 axum/锁/文件 IO），单独断言无信息量，随 handler 集成用例生效。
- 风险：`missing_required` 仅取字符串值，数字型入参视为空——与 API 口径一致。

## 8. 运行方式

```bash
cargo test api::utils::tests
cargo test
```
