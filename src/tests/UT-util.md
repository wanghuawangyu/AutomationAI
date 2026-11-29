# UT-util：util 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/util.rs` |
| 模块路径 | `crate::util` |
| 测试文件 | `src/tests/util.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/util.rs"] mod tests;` |
| 用例数 | 9 |
| 覆盖项 | `uuid32`、`now_ms`、`b64_encode` / `b64_decode`、`err_json`、`list_json`、`bad_file_name` |
| 未覆盖项 | `err_resp` / `ok_json`（薄封装，见 §7） |

## 2. 被测范围

util 的纯工具函数：ID 生成、毫秒时间戳、base64 编解码、统一响应体构造、文件名安全校验。`now_ms` 只断言单调性与当前性，不依赖固定系统时间，可并行执行。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（base64/rand/axum 为主依赖复用）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `uuid32` | `fn() -> String` | `pub` | `ut_001` ~ `ut_002` |
| I-2 | `now_ms` | `fn() -> i64` | `pub` | `ut_003` |
| I-3 | `b64_encode` / `b64_decode` | `fn(&[u8]) -> String` / `fn(&str) -> Option<Vec<u8>>` | `pub` | `ut_004` ~ `ut_005` |
| I-4 | `err_json` | `fn(code: &str, message: impl Into<String>) -> Value` | `pub` | `ut_006` |
| I-5 | `list_json` | `fn(items: Vec<Value>) -> Value` | `pub` | `ut_007` |
| I-6 | `bad_file_name` | `fn(name: &str) -> bool` | `pub` | `ut_008` ~ `ut_009` |

## 5. 用例明细

### ut_001_uuid32_is_32_lowercase_hex

- 测试目标：`uuid32` 生成 32 位小写十六进制字符串，正常路径
- 前置：无
- 步骤：
    1. 调用 `uuid32()`
        - 期望：长度等于 32
    2. 检查每个字符
        - 期望：均为十六进制字符且不含大写

### ut_002_uuid32_unique_across_calls

- 测试目标：连续两次生成的 ID 不相等，状态/不变量
- 前置：无
- 步骤：
    1. 连续调用 `uuid32()` 两次并比较
        - 期望：两次结果不相等

### ut_003_now_ms_is_monotonic_and_current

- 测试目标：`now_ms` 单调不减且与系统时间相差小于 5 秒，边界
- 前置：无
- 步骤：
    1. 连续调用 `now_ms()` 得到 `a`、`b`
        - 期望：`b >= a`
    2. 取 `SystemTime::now()` 的毫秒值 `approx`，比较 `b` 与 `approx`
        - 期望：`|b - approx| < 5000`

### ut_004_b64_roundtrip

- 测试目标：base64 编解码往返保真，覆盖空串、ASCII、中文多字节、emoji，正常路径
- 前置：样本 `["", "abc", "中国人", "😀 emoji"]`
- 步骤：
    1. 对每个样本调用 `b64_encode(s.as_bytes())`，再调用 `b64_decode(&enc)`
        - 期望：解码结果等于原始字节 `s.as_bytes()`

### ut_005_b64_decode_invalid_returns_none

- 测试目标：非法 base64 返回 None（不 panic），首尾空白被 trim，异常
- 前置：无
- 步骤：
    1. 调用 `b64_decode("!!!not-b64!!!")`
        - 期望：`None`
    2. 调用 `b64_decode("  YWJj  ")`
        - 期望：`Some(b"abc".to_vec())`

### ut_006_err_json_structure

- 测试目标：错误响应体为 `{"error":{"code","message"}}`，正常路径
- 前置：无
- 步骤：
    1. 调用 `err_json("VALIDATION_ERROR", "workspace 缺失/空")`
        - 期望：`error.code == "VALIDATION_ERROR"`、`error.message == "workspace 缺失/空"`

### ut_007_list_json_structure

- 测试目标：列表响应体包含 `items/total/page/page_size` 且计数一致，正常路径
- 前置：无
- 步骤：
    1. 调用 `list_json(vec![json!(1), json!(2)])`
        - 期望：`total == 2`、`page == 1`、`page_size == 10`、`items` 长度 2
    2. 调用 `list_json(vec![])`
        - 期望：`total == 0`

### ut_008_bad_file_name_rejects_traversals

- 测试目标：拒绝空名、路径分隔符、`..` 及其组合，异常
- 前置：样本 `["", "a/b", "a\\b", "..", "a..b", "../x", "..\\x"]`
- 步骤：
    1. 对每个样本调用 `bad_file_name`
        - 期望：全部返回 `true`

### ut_009_bad_file_name_accepts_normal_names

- 测试目标：中文、空格、多点等普通文件名通过校验，边界
- 前置：样本 `["report.xlsx", "导出 文件 v1.2.yaml", "a.b.c", "结果-2026.csv"]`
- 步骤：
    1. 对每个样本调用 `bad_file_name`
        - 期望：全部返回 `false`

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `uuid32` | 格式/唯一 | `ut_001` ~ `ut_002` | 已覆盖 |
| `now_ms` | 单调/当前 | `ut_003` | 已覆盖 |
| base64 | 往返/坏输入/trim | `ut_004` ~ `ut_005` | 已覆盖 |
| 响应体 | `err_json` / `list_json` 结构 | `ut_006` ~ `ut_007` | 已覆盖 |
| `bad_file_name` | 拒绝/放行 | `ut_008` ~ `ut_009` | 已覆盖 |

## 7. 未覆盖项与风险

- `err_resp` / `ok_json`：仅包装 axum `StatusCode` 的两行薄封装，单独断言无信息量，随 handler 集成用例生效。
- 风险：`uuid32` 唯一性为抽样检查，非全量空间证明。

## 8. 运行方式

```bash
cargo test util::tests
cargo test
```