# UT-io：io 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/io.rs` |
| 模块路径 | `crate::io` |
| 测试文件 | `src/tests/io.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/io.rs"] mod tests;` |
| 用例数 | 11 |
| 覆盖项 | `yaml_to_json`、`json_to_yaml`、`zip_bytes`、`unzip_b64`、`build_xlsx`（`pub`）与 `col_name`、`xml_escape`、`sheet_xml`（私有） |
| 未覆盖项 | Excel 客户端兼容性（见 §7） |

## 2. 被测范围

io 的导入导出层：YAML 解析与序列化、ZIP 打包/解包（base64 边界、目录条目）、xlsx 构造（最小可用包）。全部为纯函数，不依赖磁盘。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`、`zip`、`serde_yaml`（主依赖复用）
- 外部资源：内存 `Cursor`，无磁盘 IO
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `yaml_to_json` | `fn(text: &str) -> Result<Value, String>` | `pub` | `ut_001` ~ `ut_002` |
| I-2 | `json_to_yaml` | `fn(v: &Value) -> String` | `pub` | `ut_003` |
| I-3 | `zip_bytes` | `fn(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String>` | `pub` | `ut_004` |
| I-4 | `unzip_b64` | `fn(b64: &str) -> Result<BTreeMap<String, Vec<u8>>, String>` | `pub` | `ut_004` ~ `ut_006` |
| I-5 | `col_name` | `fn(idx: usize) -> String` | 私有 | `ut_007` |
| I-6 | `xml_escape` | `fn(s: &str) -> String` | 私有 | `ut_008` |
| I-7 | `sheet_xml` | `fn(rows: &[Vec<String>]) -> String` | 私有 | `ut_009` |
| I-8 | `build_xlsx` | `fn(sheet1_rows: &[Vec<String>], sheet2_rows: &[Vec<String>]) -> Result<Vec<u8>, String>` | `pub` | `ut_010` ~ `ut_011` |

## 5. 用例明细

### ut_001_yaml_to_json_maps_nested_and_types

- 测试目标：YAML 映射、嵌套、数组与数字/布尔/中文类型保真，正常路径
- 前置：YAML 文本含 `name`、`count: 3`、`flag: true`、`items` 列表、`nested.key: 值`
- 步骤：
    1. 调用 `yaml_to_json(y)`
        - 期望：`name == "op-a"`、`count == 3`、`flag == true`
    2. 检查数组与嵌套值
        - 期望：`items == ["a","b"]`、`nested.key == "值"`

### ut_002_yaml_to_json_invalid_returns_err

- 测试目标：非法 YAML 返回带前缀的错误信息，异常
- 前置：输入 `"name: [unclosed"`
- 步骤：
    1. 调用 `yaml_to_json("name: [unclosed")`
        - 期望：`Err(String)`，文本含「YAML 解析失败」

### ut_003_json_yaml_json_roundtrip

- 测试目标：JSON → YAML → JSON 往返保真（对象/数组/中文），状态/不变量
- 前置：`v = {"name":"wf-部署","nodes":[{"label":"节点"}],"edges":[]}`
- 步骤：
    1. 调用 `json_to_yaml(&v)`
        - 期望：文本含 `name: wf-部署`
    2. 对 YAML 文本调用 `yaml_to_json`
        - 期望：结果与 `v` 完全相等

### ut_004_zip_roundtrip_preserves_files

- 测试目标：打包再解包后文件集合与字节内容完全一致，正常路径
- 前置：两个文件：`workflow.yaml`、`ops/中文说明.yaml`
- 步骤：
    1. 调用 `zip_bytes(&files)`，再以 `b64_encode` 结果调用 `unzip_b64`
        - 期望：解包文件数等于 2
    2. 逐个比较文件名与内容
        - 期望：每个文件的字节与原始内容一致

### ut_005_unzip_b64_invalid_base64_errs

- 测试目标：非法 base64 输入返回错误，异常
- 前置：输入 `"!!!bad!!!"`
- 步骤：
    1. 调用 `unzip_b64("!!!bad!!!")`
        - 期望：`Err(String)`，文本含 `base64`

### ut_006_unzip_b64_skips_directory_entries

- 测试目标：ZIP 中的目录条目被跳过，只收集文件，边界
- 前置：用 `zip::ZipWriter` 构造含 `ops/` 目录与 `ops/a.yaml` 文件的包
- 步骤：
    1. 对包字节做 base64 后调用 `unzip_b64`
        - 期望：返回 1 个条目
    2. 检查键集合
        - 期望：含 `ops/a.yaml`，不含目录条目

### ut_007_col_name_excel_letters

- 测试目标：列号转换为 Excel 列名，覆盖个位/末位/进位/双字母末位，边界
- 前置：无
- 步骤：
    1. 依次调用 `col_name(0)`、`col_name(25)`、`col_name(26)`、`col_name(701)`
        - 期望：依次为 `"A"`、`"Z"`、`"AA"`、`"ZZ"`

### ut_008_xml_escape_escapes_specials

- 测试目标：XML 特殊字符 `& < > "` 转义，非特殊字符原样，边界
- 前置：无
- 步骤：
    1. 调用 `xml_escape("a&b<c>d\"e")`
        - 期望：`"a&amp;b&lt;c&gt;d&quot;e"`
    2. 调用 `xml_escape("中文")`
        - 期望：`"中文"`（不转义）

### ut_009_sheet_xml_cell_kinds

- 测试目标：worksheet 单元格按类型渲染：文本走 inlineStr，数字走 `<v>`，文本转义，正常路径
- 前置：单行 `["ops", "42", "a<b"]`
- 步骤：
    1. 调用 `sheet_xml(&[row])`
        - 期望：含 `<c r="A1" t="inlineStr">`
    2. 检查数字与文本单元格
        - 期望：含 `<c r="B1"><v>42</v></c>`，含 `a&lt;b`
    3. 检查文档头
        - 期望：以 `<?xml version="1.0" encoding="UTF-8"?>` 开头

### ut_010_build_xlsx_produces_valid_package

- 测试目标：xlsx 产出为可解包的合法包且包含全部必需部件，正常路径
- 前置：sheet1 两行（表头 + `["r1","任务"]`），sheet2 两行
- 步骤：
    1. 调用 `build_xlsx(...)`，对结果 base64 后 `unzip_b64`
        - 期望：包含 `[Content_Types].xml`、`xl/workbook.xml`、`xl/worksheets/sheet1.xml`、`xl/worksheets/sheet2.xml`
    2. 读取 `sheet1.xml` 文本
        - 期望：含中文数据 `任务`，且不含 `运行历史`

### ut_011_build_xlsx_empty_rows_ok

- 测试目标：仅表头、第二表为空时不 panic 且仍产出合法 worksheet，边界
- 前置：sheet1 为 `[["h"]]`，sheet2 为空
- 步骤：
    1. 调用 `build_xlsx(&[vec!["h".into()]], &[])`
        - 期望：返回字节长度 > 0
    2. 解包并读取 `sheet2.xml`
        - 期望：含 `<sheetData>` 骨架

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| YAML | 映射/类型/嵌套/非法/往返 | `ut_001` ~ `ut_003` | 已覆盖 |
| ZIP | 往返/坏 base64/目录条目 | `ut_004` ~ `ut_006` | 已覆盖 |
| xlsx 渲染 | 列名/转义/单元格类型/部件/空表 | `ut_007` ~ `ut_011` | 已覆盖 |

## 7. 未覆盖项与风险

- xlsx 的 Excel 客户端兼容性（openpyxl 实读）由 `tests/ui/` 导出用例覆盖（断言表头与行数），单测只保证包结构与 XML 形态。
- 风险：超大 ZIP（>100MB）未做压力用例，由应用层 `op_import_max_bytes` 限制保护。

## 8. 运行方式

```bash
cargo test io::tests
cargo test
```