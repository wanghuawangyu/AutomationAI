# UT-executor：executor 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/executor.rs` |
| 模块路径 | `crate::executor` |
| 测试文件 | `src/tests/executor.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/executor.rs"] mod tests;` |
| 用例数 | 24 |
| 覆盖项 | `build_script_bytes`、`resolve_json_path`、`parse_prompt_outputs`（均为私有纯函数） |
| 未覆盖项 | `execute`（异步主流程）、`normalize_workspace`、`tokenize_args`（见 §7） |

## 2. 被测范围

executor 负责单次执行：落脚本文件 → 起子进程 → 收 stdout/stderr/退出码 → 按协议解析出参。本文件只覆盖纯函数层：脚本字节构造（PowerShell 中文编码防护）、JSON 路径解析、prompt 结果解析的四种模式（`outputs` 出参 K/V + `rawOutput` 解析值/回退）。异步子进程编排（超时 kill、stdin 注入）依赖真实进程与工作区，划归 `tests/ui/` 集成测试。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（主依赖复用），无新增 dev-deps
- 外部资源：`std::env::temp_dir()` 临时文件（`ut_020` ~ `ut_022`、`ut_024`，用后删除）
- 前置条件：无（不依赖 RUN_DIR / OnceLock / 网络）

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `build_script_bytes` | `fn(ctype: &str, content: &str) -> Vec<u8>` | 私有 | `ut_001` ~ `ut_003` |
| I-2 | `resolve_json_path` | `fn(root: &Value, path: &str) -> Option<&Value>` | 私有 | `ut_004` ~ `ut_009` |
| I-3 | `parse_prompt_result` | `fn(client: &Value, op: &Value, stdout: &str, outputs_file: &PathBuf) -> (Value, String)` | 私有 | `ut_010` ~ `ut_024` |

## 5. 用例明细

### ut_001_powershell_bom_prologue_then_content

- 测试目标：PowerShell 脚本字节为 UTF-8 BOM + 输出编码前导 + 用户正文，且前导先于正文，正常路径
- 前置：无
- 步骤：
    1. 调用 `build_script_bytes("powershell", "Write-Output \"中国人\"")`，检查前 3 字节
        - 期望：`[0xEF, 0xBB, 0xBF]`（PS5.1 无 BOM 会按 ANSI/GBK 解析）
    2. 将字节转为 UTF-8 字符串，比较 `[Console]::OutputEncoding` 与 `Write-Output` 的下标
        - 期望：前导下标 < 正文下标
    3. 检查字符串内容
        - 期望：含 `$OutputEncoding = [System.Text.Encoding]::UTF8`
    4. 检查字符串结尾
        - 期望：以 `Write-Output "中国人"` 原样结尾

### ut_002_non_powershell_bytes_are_plain_utf8

- 测试目标：bash / python / prompt 三类脚本字节为纯 UTF-8，不加 BOM 与前导，正常路径
- 前置：`content = "print(\"中国人\")"`
- 步骤：
    1. 对 `t ∈ {"bash", "python", "prompt"}` 分别调用 `build_script_bytes(t, content)`
        - 期望：返回字节与 `content.as_bytes()` 完全相等

### ut_003_powershell_empty_content_still_has_bom_and_prologue

- 测试目标：空正文的 PowerShell 脚本仍带 BOM 与输出编码前导，边界
- 前置：无
- 步骤：
    1. 调用 `build_script_bytes("powershell", "")`
        - 期望：字节长度 > 3
    2. 去掉前 3 字节 BOM 后转字符串并检查
        - 期望：含 `[Console]::OutputEncoding = [System.Text.Encoding]::UTF8`

### ut_004_path_hit_top_level_field

- 测试目标：`$.字段` 命中顶层字段时返回字段值，正常路径
- 前置：`root = {"text":"hello word"}`
- 步骤：
    1. 调用 `resolve_json_path(&root, "$.text")`
        - 期望：`Some(&json!("hello word"))`

### ut_005_path_hit_nested_object

- 测试目标：多级 `$.a.b` 命中嵌套对象字段，正常路径
- 前置：`root = {"usage":{"input_tokens":17112}}`
- 步骤：
    1. 调用 `resolve_json_path(&root, "$.usage.input_tokens")`
        - 期望：`Some(&json!(17112))`

### ut_006_path_hit_array_index

- 测试目标：路径中的数组下标定位元素，正常路径
- 前置：`root = {"list":[{"text":"a"},{"text":"b"}]}`
- 步骤：
    1. 调用 `resolve_json_path(&root, "$.list.1.text")`
        - 期望：`Some(&json!("b"))`

### ut_007_path_dollar_or_empty_returns_root

- 测试目标：`$`、空串、`$.` 三种根路径写法均返回根节点，边界
- 前置：`root = {"a":1}`
- 步骤：
    1. 依次调用 `resolve_json_path(&root, "$")`、`resolve_json_path(&root, "")`、`resolve_json_path(&root, "$.")`
        - 期望：三次均返回 `Some(&root)`

### ut_008_path_bare_name_without_dollar

- 测试目标：不带 `$` 前缀的裸字段名同样命中（宽松口径），边界
- 前置：`root = {"text":"x"}`
- 步骤：
    1. 调用 `resolve_json_path(&root, "text")`
        - 期望：`Some(&json!("x"))`

### ut_009_path_miss_returns_none

- 测试目标：键不存在、标量续取、对象取下标、下标越界四类未命中均返回 None，异常
- 前置：`root = {"text":"x"}`
- 步骤：
    1. 调用 `resolve_json_path(&root, "$.nope")`
        - 期望：`None`
    2. 调用 `resolve_json_path(&root, "$.text.sub")`
        - 期望：`None`（标量下继续取）
    3. 调用 `resolve_json_path(&root, "$.list.0")`
        - 期望：`None`（对象按数组下标取）
    4. 调用 `resolve_json_path(&root, "$.arr.99")`
        - 期望：`None`（下标越界）

### ut_010_json_hit_raw_output_is_parsed_value

- 测试目标：json 模式路径命中时，`rawOutput` = 命中值；无出参声明时 `outputs` 为空对象，正常路径
- 前置：client `{"type":"prompt","outputMode":"json","outputJsonPath":"$.text"}`，op 未声明出参
- 步骤：
    1. 以 stdout `{"text":"hello word"}`、空 `outputs_file` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "hello word"`

### ut_011_json_hit_object_serialized_to_raw

- 测试目标：json 模式命中对象节点时，`rawOutput` 为该节点的 JSON 序列化字符串，正常路径
- 前置：client 路径 `$.usage`
- 步骤：
    1. 以 stdout `{"usage":{"input_tokens":41}}` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "{\"input_tokens\":41}"`

### ut_012_json_miss_falls_back_to_stdout_raw

- 测试目标：json 路径未命中时 `rawOutput` 回退 stdout 原文（保留 CRLF），异常
- 前置：stdout `"{\"other\":\"x\"}\r\n"`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == stdout`（含 `\r\n` 的原文）

### ut_013_json_invalid_stdout_falls_back_to_raw

- 测试目标：stdout 不是合法 JSON 时 `rawOutput` 回退原文，异常
- 前置：stdout `"plain text output"`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "plain text output"`

### ut_014_json_blank_stdout_falls_back_to_blank_raw

- 测试目标：stdout 全空白时解析不到，`rawOutput` 回退原文，边界
- 前置：stdout `"  \r\n"`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "  \r\n"`

### ut_015_jsonl_extracts_array_of_values

- 测试目标：jsonl 模式逐行解析，`rawOutput` 为各行路径值组成的 JSON 数组字符串，正常路径
- 前置：stdout `"{\"text\":\"line1\"}\n{\"text\":\"line2\"}\n"`，client 路径 `$.text`
- 步骤：
    1. 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "[\"line1\",\"line2\"]"`

### ut_016_jsonl_broken_line_kept_as_raw

- 测试目标：jsonl 中某行非 JSON 时该行原文入数组，异常
- 前置：stdout `"{\"text\":\"ok\"}\nnot-json\n"`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "[\"ok\",\"not-json\"]"`

### ut_017_jsonl_empty_output_falls_back_to_blank_raw

- 测试目标：jsonl 模式空输出解析不到，`rawOutput` 回退空原文，边界
- 前置：stdout `""`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == ""`

### ut_018_text_mode_raw_is_stdout

- 测试目标：text 模式不做结构化解析，`rawOutput` = stdout 原文，正常路径
- 前置：client `{"type":"prompt","outputMode":"text"}`，stdout `{"text":"x"}`
- 步骤：
    1. 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "{\"text\":\"x\"}"`

### ut_019_no_output_mode_raw_is_stdout

- 测试目标：未配置 `outputMode` 的 prompt Client 不解析，`rawOutput` = stdout 原文，边界
- 前置：client `{"type":"prompt"}`，stdout `{"text":"x"}`
- 步骤：
    1. 调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "{\"text\":\"x\"}"`

### ut_020_undeclared_outputs_ignore_file

- 测试目标：未声明出参时 `outputs` 为空对象，`rawOutput` 取 jsonPath 解析值，`outputs_file` 不参与，正常路径
- 前置：临时文件内容 `{"text":"from-file"}`，stdout `{"text":"from-stdout"}`
- 步骤：
    1. 以 client 路径 `$.text`、未声明出参调用 `parse_prompt_result`
        - 期望：`outputs == {}`，`raw == "from-stdout"`（文件被忽略）

### ut_021_declared_outputs_take_from_file

- 测试目标：声明出参且文件存在时按出参名从文件取值，正常路径
- 前置：op 声明 `["answer","score"]`，文件 `{"answer":"A","score":9}`，client 路径 `$`
- 步骤：
    1. 调用 `parse_prompt_result`
        - 期望：`outputs == {"answer":"A","score":9}`，`raw == "ignored"`（stdout 非 JSON 回退原文）

### ut_022_declared_outputs_missing_key_falls_back_to_stdout_parse

- 测试目标：文件中缺某出参键时，该键回退 stdout 解析值，异常
- 前置：op 声明 `["answer","text"]`，文件 `{"answer":"A"}`，stdout `{"text":"from-stdout"}`
- 步骤：
    1. 以 client 路径 `$.text` 调用 `parse_prompt_result`
        - 期望：`outputs == {"answer":"A","text":"from-stdout"}`，`raw == "from-stdout"`

### ut_023_declared_outputs_without_file_all_empty

- 测试目标：`outputs_file` 缺失时声明出参全部置空字符串，边界
- 前置：op 声明 `["a","b"]`，`outputs_file` 为空路径
- 步骤：
    1. 以 stdout `{"text":"x"}` 调用 `parse_prompt_result`
        - 期望：`outputs == {"a":"","b":""}`，`raw == "x"`

### ut_024_declared_outputs_fallback_null_stdout_parse_is_empty

- 测试目标：文件缺键且 text 模式无结构化解析时回退空字符串，边界
- 前置：op 声明 `["answer","text"]`，文件 `{"answer":"A"}`，client 为 text 模式
- 步骤：
    1. 以 stdout `"raw"` 调用 `parse_prompt_result`
        - 期望：`outputs == {"answer":"A","text":""}`，`raw == "raw"`

## 5.1 增量（2026-12-14）：powershell 顶层 exit 改写（W11）

> 背景：dot-source 模式下用户脚本顶层 `exit N` 只会「从脚本返回」，不传播进程退出码——`run.ps1` inner 以 `$rc = 0` 收尾，rc 文件恒写 0，`exit 1` 被判成功。修复：`build_script_bytes` 对 powershell 正文做顶层 exit 改写（`convert_powershell_exit`），`run.ps1` inner 读取 `$global:W_AI_AUTO_EXIT_CODE` 覆盖 rc；副作用消除：原行为下 exit 会跳过 inner 的 OUTPUT_ARGS 协议回写导致出参丢失。

### ut_034_powershell_top_level_exit_number_rewritten

- 测试目标：顶层 `exit 1` 改写为 `$global:W_AI_AUTO_EXIT_CODE = 1` + `return`
- 前置：正文 `Write-Output before\exit 1`
- 步骤：
    1. 调用 `build_script_bytes("powershell", src)` 转 UTF-8
        - 期望：含改写行；原 `exit 1` 行消失；`Write-Output before` 保留

### ut_035_powershell_bare_exit_rewritten_to_zero

- 测试目标：顶层裸 `exit` 改写为退出码 0
- 步骤：
    1. 正文 `do-work\exit`
        - 期望：含 `$global:W_AI_AUTO_EXIT_CODE = 0` + `return`

### ut_036_powershell_indented_exit_rewritten

- 测试目标：带缩进的顶层 exit（trim 后匹配）同样改写
- 步骤：
    1. 正文块内 `    exit 2`
        - 期望：含 `$global:W_AI_AUTO_EXIT_CODE = 2` + `return`

### ut_037_powershell_expression_exit_kept_as_is

- 测试目标：表达式形式与字符串内出现不误伤
- 前置：正文含 `exit ($code)` 与 `Write-Output "exit 1 is text"`
- 步骤：
    1. 调用 `build_script_bytes`
        - 期望：两行原样保留；不产生全局变量改写

### ut_038_powershell_no_exit_keeps_content_verbatim

- 测试目标：无 exit 的脚本逐字节保留（含尾部换行）
- 步骤：
    1. 调用 `build_script_bytes`
        - 期望：输出以源正文结尾

### ut_039_powershell_exit_rewrite_keeps_trailing_newline

- 测试目标：改写后尾部换行不丢失
- 步骤：
    1. 正文 `exit 1\n`
        - 期望：输出以 `return\n` 结尾

### wr_ps_05_user_exit_code_propagates_and_protocol_kept

- 测试目标：包装脚本 live 回归——改写后的 main 经 run.ps1 执行后 rc 文件落 `1`
- 前置：main.ps1 为 executor 改写后形态（`Write-Output 'before'` + `$global:W_AI_AUTO_EXIT_CODE = 1` + `return`）
- 步骤：
    1. 启动 `run.ps1` 五参数调用，等待结束
        - 期望：rc 文件 `1`；stdout 含 `before`；stderr 为空；wrapper 正常收尾（退出码 0，rc 信息由 rc 文件承载）
- 注：`execute()` 全链路（真实 OP + executor 转换）由 `tests/ui/test_exec.py::test_tc_x7_powershell_exit_code_semantics` 覆盖。

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `build_script_bytes` | PS BOM/前导顺序/正文保留、空正文、非 PS 三类型 | `ut_001` ~ `ut_003` | 已覆盖 |
| `convert_powershell_exit`（W11） | 顶层 exit 整数/裸 exit/缩进改写、表达式与字符串不误伤、无 exit 原样、尾部换行 | `ut_034` ~ `ut_039` | 已覆盖 |
| `run.ps1` × 改写后 main（live） | rc 文件落用户 exit 值、协议回写不被跳过 | `wr_ps_05` | 已覆盖 |
| `resolve_json_path` | 顶层/嵌套/数组/根路径/裸名/四类未命中 | `ut_004` ~ `ut_009` | 已覆盖 |
| `parse_prompt_result`（json） | raw=命中标量/对象序列化、未命中兜底、非法 JSON、空白 | `ut_010` ~ `ut_014` | 已覆盖 |
| `parse_prompt_result`（jsonl） | 数组提取、坏行兜底、空输出 | `ut_015` ~ `ut_017` | 已覆盖 |
| `parse_prompt_result`（text/缺省） | raw=stdout 原文 | `ut_018` ~ `ut_019` | 已覆盖 |
| `parse_prompt_result`（outputs_file） | 未声明→空对象且忽略文件/按名取值/缺键回退/无文件全空/text 回退空串 | `ut_020` ~ `ut_024` | 已覆盖 |

## 7. 未覆盖项与风险

- `execute()`：异步主流程，需要真实子进程、工作区与超时编排，属集成层。中文编码端到端由 `tests/ui/test_encoding.py`（真实 powershell.exe / python 子进程）覆盖。
- `normalize_workspace`：依赖 `RUN_DIR` 的 `OnceLock` 进程级全局状态，单测需串行化改造（`serial_test` 或注入 run_dir 参数），当前不做；其行为由集成用例间接覆盖。
- `tokenize_args`：prompt `argsTemplate` 分词器，尚无独立用例；建议后续从 `ut_025` 起补齐占位符替换与引号分词。
- 风险：PowerShell 编码前导位于用户正文之前，若正文以 `param(...)` 开头会被 PS5.1 拒绝（param 必须是首语句）。本系统 OP 正文约定为纯脚本体（入参经环境变量注入），不使用 `param()`；如需支持需改为 `-Command` 包装方案。

## 8. 运行方式

```bash
cargo test executor::tests
cargo test
```