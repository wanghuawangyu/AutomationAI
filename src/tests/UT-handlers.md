# UT-handlers：handlers 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/handlers.rs` |
| 模块路径 | `crate::handlers` |
| 测试文件 | `src/tests/handlers.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/handlers.rs"] mod tests;` |
| 用例数 | 13 |
| 覆盖项 | `resolve_workspace`、`client_binding_errors`、`terminate_via_terminating`、`missing_required`、`reachable`（均为私有纯函数） |
| 未覆盖项 | axum handler 本体（见 §7） |

## 2. 被测范围

handlers 的 HTTP 层下纯函数：运行时继承级联的 workspace 解析、执行前 Client 绑定校验、终止分支判定、必填入参校验、DAG 可达性。axum 处理器依赖 `App` / DB / 路由状态，划归 `tests/ui/` 集成测试。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（主依赖复用）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `resolve_workspace` | `fn(body_ws: Option<&str>, def_ws: &str) -> Option<String>` | 私有 | `ut_001` ~ `ut_004` |
| I-2 | `client_binding_errors` | `fn(nodes: &Value, exists: &dyn Fn(&str) -> bool) -> Vec<String>` | 私有 | `ut_005` ~ `ut_007` |
| I-3 | `terminate_via_terminating` | `fn(kind: &str, has_running: bool) -> bool` | 私有 | `ut_008` ~ `ut_009` |
| I-4 | `missing_required` | `fn(def: &Value, inputs: &Value) -> Vec<String>` | 私有 | `ut_010` ~ `ut_011` |
| I-5 | `reachable` | `fn(root: &str, adj: &HashMap<String, Vec<String>>) -> HashSet<String>` | 私有 | `ut_012` ~ `ut_013` |

## 5. 用例明细

### ut_001_resolve_workspace_body_takes_priority

- 测试目标：请求传入的 workspace 优先于定义值，正常路径
- 前置：无
- 步骤：
    1. 调用 `resolve_workspace(Some("/body"), "/def")`
        - 期望：`Some("/body")`

### ut_002_resolve_workspace_falls_back_to_definition

- 测试目标：请求未传、空串、纯空白时回退定义值，边界
- 前置：定义值 `"/def"`
- 步骤：
    1. 调用 `resolve_workspace(None, "/def")`
        - 期望：`Some("/def")`
    2. 调用 `resolve_workspace(Some(""), "/def")`
        - 期望：`Some("/def")`
    3. 调用 `resolve_workspace(Some("   "), "/def")`
        - 期望：`Some("/def")`

### ut_003_resolve_workspace_both_empty_is_none

- 测试目标：请求值与定义值皆空时返回 None（execute 层转 400 VALIDATION_ERROR），异常
- 前置：无
- 步骤：
    1. 调用 `resolve_workspace(None, "")`
        - 期望：`None`
    2. 调用 `resolve_workspace(Some(""), "")`
        - 期望：`None`

### ut_004_resolve_workspace_trims_effective_value

- 测试目标：生效值对请求值与定义值两侧都做 trim，边界
- 前置：无
- 步骤：
    1. 调用 `resolve_workspace(Some("  /w  "), "")`
        - 期望：`Some("/w")`
    2. 调用 `resolve_workspace(None, " /d ")`
        - 期望：`Some("/d")`

### ut_005_client_binding_errors_reports_missing_and_unknown

- 测试目标：未绑定与绑定不存在的 Client 分别报错并带节点 label；start/end 节点跳过，正常路径
- 前置：nodes 含 start、未绑定 op（n1）、坏 clientId（n2）、有效 clientId（n3）；存在性判定仅 `ok00000000000000000000000000000` 为 true
- 步骤：
    1. 调用 `client_binding_errors(&nodes, &exists)`
        - 期望：返回 2 条错误
    2. 检查第 1 条文本
        - 期望：含「未绑定 Client」且含 `n1`
    3. 检查第 2 条文本
        - 期望：含「Client 不存在」且含 `n2`

### ut_006_client_binding_errors_passes_when_all_bound

- 测试目标：全部 op 节点绑定且 Client 存在时校验通过，正常路径
- 前置：nodes 含 1 个已绑定 op 与 1 个 end；存在性判定恒 true
- 步骤：
    1. 调用 `client_binding_errors(&nodes, &|_| true)`
        - 期望：返回空 `Vec`

### ut_007_client_binding_errors_empty_nodes_ok

- 测试目标：nodes 为 Null 或空数组时校验通过（导入包允许未绑定场景），边界
- 前置：存在性判定恒 false
- 步骤：
    1. 调用 `client_binding_errors(&Value::Null, &|_| false)`
        - 期望：返回空 `Vec`
    2. 调用 `client_binding_errors(&json!([]), &|_| false)`
        - 期望：返回空 `Vec`

### ut_008_terminate_via_terminating_workflow_always_converges

- 测试目标：workflow Run 一律走 terminating 收敛（即使尚无 running step），状态/不变量
- 前置：无
- 步骤：
    1. 调用 `terminate_via_terminating("workflow", false)`
        - 期望：`true`
    2. 调用 `terminate_via_terminating("workflow", true)`
        - 期望：`true`

### ut_009_terminate_via_terminating_op_requires_running_step

- 测试目标：op Run 仅在存在 running step 时走 terminating，否则瞬时 cancelled，状态/不变量
- 前置：无
- 步骤：
    1. 调用 `terminate_via_terminating("op", false)`
        - 期望：`false`
    2. 调用 `terminate_via_terminating("op", true)`
        - 期望：`true`

### ut_010_missing_required_lists_unfilled_required_params

- 测试目标：required 且无默认值且未传/空串的参数列入缺失清单；有默认或非 required 的豁免，正常路径
- 前置：定义 4 个参数：a（必填无默认）、b（必填有默认 `x`）、c（非必填）、d（必填）
- 步骤：
    1. 以 inputs `{"d":""}` 调用 `missing_required`
        - 期望：`vec!["a", "d"]`（b 有默认豁免，c 非必填跳过，d 传空串仍算未传）
    2. 以 inputs `{"a":"1","d":"2"}` 调用
        - 期望：返回空 `Vec`

### ut_011_missing_required_empty_or_malformed_defs_pass

- 测试目标：空或非数组的参数定义不产生缺失项，边界
- 前置：inputs `{}`
- 步骤：
    1. 调用 `missing_required(&Value::Null, &json!({}))`
        - 期望：返回空 `Vec`
    2. 调用 `missing_required(&json!([]), &json!({}))`
        - 期望：返回空 `Vec`

### ut_012_reachable_chain_cycle_and_empty_root

- 测试目标：链式可达、环不死循环、空 root 返回空集合，边界
- 前置：邻接表 `s→a`、`a→b`、`b→a`、`a→end`
- 步骤：
    1. 调用 `reachable("s", &g)`
        - 期望：结果同时包含 `s`、`a`、`b`、`end`
    2. 调用 `reachable("", &g)`
        - 期望：返回空 `HashSet`

### ut_013_reachable_reverse_graph_excludes_unrelated

- 测试目标：反向图遍历不混入孤立子图节点，正常路径
- 前置：邻接表 `end→b`、`b→a`、`x→y`
- 步骤：
    1. 调用 `reachable("end", &g)`
        - 期望：包含 `end`、`b`、`a`
    2. 检查结果中的 `x`、`y`
        - 期望：均不包含（孤立子图不可达）

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `resolve_workspace` | 优先级/回退/皆空/trim | `ut_001` ~ `ut_004` | 已覆盖 |
| `client_binding_errors` | 缺失/未知/全绑定/空集 | `ut_005` ~ `ut_007` | 已覆盖 |
| `terminate_via_terminating` | workflow 恒收敛、op 条件收敛 | `ut_008` ~ `ut_009` | 已覆盖 |
| `missing_required` | 缺失清单/默认豁免/空定义 | `ut_010` ~ `ut_011` | 已覆盖 |
| `reachable` | 链式/环/空 root/反向排除 | `ut_012` ~ `ut_013` | 已覆盖 |

## 7. 未覆盖项与风险

- axum handler（`ops_create` / `job_run` / …）：依赖 `Arc<App>`（DB 连接 + tokio 状态），由 `tests/ui/` 集成用例覆盖（`test_workspace.py`、`test_client_binding.py` 等）。
- 风险：`missing_required` 仅按字符串取 `as_str`，数字型传入值会被视为空——与当前 API 入参口径一致；若后续支持数字入参需同步调整。

## 8. 运行方式

```bash
cargo test handlers::tests
cargo test
```