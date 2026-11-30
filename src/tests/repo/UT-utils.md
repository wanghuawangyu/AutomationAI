# UT-utils：utils 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/utils.rs` |
| 模块路径 | `crate::repo::utils` |
| 测试文件 | `src/tests/repo/utils.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/utils.rs"] mod tests;` |
| 用例数 | 3 |

## 2. 被测范围

DB 层公共工具：行→JSON 映射与 JSON↔TEXT 参数转换。被各表模块复用。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `txt` | `fn(&Value) -> Option<String>` | pub | `ut_001` ~ `ut_003` |
| I-2 | `stx` | `fn(&Value) -> String` | pub | `ut_001` ~ `ut_003` |
| I-3 | `q_map` | `fn(&Row, &[&str]) -> Map<String, Value>` | pub | `ut_001` ~ `ut_003` |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/utils.rs` 中的 `fn` 一一对应。

### ut_001_txt_maps_null_string_and_scalar
- 测试目标：txt 三态映射，边界
- 前置：无
- 步骤：
    1. 调用/构造：null/string/number/bool
        - 期望：None / Some 原样 / 字符串化

### ut_002_stx_defaults_null_to_empty
- 测试目标：stx null→空串，边界
- 前置：无
- 步骤：
    1. 调用/构造：null 与 '/w'
        - 期望："" 与 "/w"

### ut_003_q_map_maps_by_name_and_missing_col_is_null
- 测试目标：q_map 按名映射 + 缺列 Null，边界
- 前置：无
- 步骤：
    1. 调用/构造：t(id,n) + ghost 列
        - 期望：id/n 命中，ghost=Null

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `txt` | null/string/number/bool 三态 | `ut_001` ~ `ut_003` | 已覆盖 |
| `stx` | null 兜底 | `ut_001` ~ `ut_003` | 已覆盖 |
| `q_map` | 按名映射/缺列容错 | `ut_001` ~ `ut_003` | 已覆盖 |

## 7. 未覆盖项与风险

- 无显著未覆盖项。

## 8. 运行方式

```bash
cargo test crate::repo::utils::tests
cargo test
```
