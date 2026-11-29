//! src/io.rs 的单元测试。文档：src/tests/UT-io.md
//!
//! 覆盖：YAML↔JSON 往返（含中文/类型保真/非法输入）、ZIP 打包解包往返（base64 层）、
//! 目录条目跳过、xlsx 构造（列名/转义/数字与文本单元格/包结构）。全为纯函数。

use super::*;
use crate::util::b64_encode;
use serde_json::json;
use std::collections::BTreeMap;

// ---------- yaml_to_json / json_to_yaml（001~003） ----------

/// UT-io-001: YAML → JSON：映射、嵌套、数组、类型保真（数字/布尔）
#[test]
fn ut_001_yaml_to_json_maps_nested_and_types() {
    let y = "name: op-a\ncount: 3\nflag: true\nitems:\n  - a\n  - b\nnested:\n  key: 值\n";
    let v = yaml_to_json(y).unwrap();
    assert_eq!(v["name"], json!("op-a"));
    assert_eq!(v["count"], json!(3));
    assert_eq!(v["flag"], json!(true));
    assert_eq!(v["items"], json!(["a", "b"]));
    assert_eq!(v["nested"]["key"], json!("值"), "中文值保真");
}

/// UT-io-002: 非法 YAML → Err，错误信息带前缀
#[test]
fn ut_002_yaml_to_json_invalid_returns_err() {
    let e = yaml_to_json("name: [unclosed").unwrap_err();
    assert!(e.contains("YAML 解析失败"), "{}", e);
}

/// UT-io-003: JSON → YAML → JSON 往返保真（对象/数组/中文）
#[test]
fn ut_003_json_yaml_json_roundtrip() {
    let v = json!({"name": "wf-部署", "nodes": [{"label": "节点"}], "edges": []});
    let y = json_to_yaml(&v);
    assert!(y.contains("name: wf-部署"), "yaml 文本含中文: {}", y);
    assert_eq!(yaml_to_json(&y).unwrap(), v, "往返保真");
}

// ---------- zip_bytes / unzip_b64（004~006） ----------

fn sample_files() -> BTreeMap<String, Vec<u8>> {
    let mut m = BTreeMap::new();
    m.insert("workflow.yaml".to_string(), b"name: demo\n".to_vec());
    m.insert(
        "ops/中文说明.yaml".to_string(),
        "content: print(\"中文\")\n".as_bytes().to_vec(),
    );
    m
}

/// UT-io-004: 打包 → base64 解包往返：文件集合与内容字节完全一致
#[test]
fn ut_004_zip_roundtrip_preserves_files() {
    let files = sample_files();
    let bytes = zip_bytes(&files).unwrap();
    let out = unzip_b64(&b64_encode(&bytes)).unwrap();
    assert_eq!(out.len(), files.len());
    for (name, data) in &files {
        assert_eq!(out.get(name).unwrap(), data, "内容保真: {}", name);
    }
}

/// UT-io-005: 非法 base64 → Err
#[test]
fn ut_005_unzip_b64_invalid_base64_errs() {
    let e = unzip_b64("!!!bad!!!").unwrap_err();
    assert!(e.contains("base64"), "{}", e);
}

/// UT-io-006: 目录条目被跳过（只收集文件）
#[test]
fn ut_006_unzip_b64_skips_directory_entries() {
    // 直接用 zip crate 构造含目录条目的压缩包
    let mut cur = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut cur);
        w.add_directory("ops/", zip::write::FileOptions::default())
            .unwrap();
        w.start_file("ops/a.yaml", zip::write::FileOptions::default())
            .unwrap();
        w.write_all(b"x: 1").unwrap();
        w.finish().unwrap();
    }
    let out = unzip_b64(&b64_encode(&cur.into_inner())).unwrap();
    assert_eq!(out.len(), 1, "目录条目不计入");
    assert!(out.contains_key("ops/a.yaml"));
}

// ---------- col_name / xml_escape / sheet_xml（007~009） ----------

/// UT-io-007: 列号 → Excel 列名（0→A、25→Z、26→AA、701→ZZ）
#[test]
fn ut_007_col_name_excel_letters() {
    assert_eq!(col_name(0), "A");
    assert_eq!(col_name(25), "Z");
    assert_eq!(col_name(26), "AA");
    assert_eq!(col_name(701), "ZZ");
}

/// UT-io-008: XML 特殊字符转义（& < > "）
#[test]
fn ut_008_xml_escape_escapes_specials() {
    assert_eq!(xml_escape("a&b<c>d\"e"), "a&amp;b&lt;c&gt;d&quot;e");
    assert_eq!(xml_escape("中文"), "中文", "非特殊字符原样");
}

/// UT-io-009: sheet 单元格渲染：数字走 <v>，文本走 inlineStr 且转义
#[test]
fn ut_009_sheet_xml_cell_kinds() {
    let xml = sheet_xml(&[vec!["ops".into(), "42".into(), "a<b".into()]]);
    assert!(
        xml.contains("<c r=\"A1\" t=\"inlineStr\">"),
        "文本单元格 inlineStr"
    );
    assert!(
        xml.contains("<c r=\"B1\"><v>42</v></c>"),
        "数字单元格直接 <v>"
    );
    assert!(xml.contains("a&lt;b"), "文本内容转义");
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
}

// ---------- build_xlsx（010~011） ----------

/// UT-io-010: build_xlsx 产出可解包的合法包，含全部必需部件
#[test]
fn ut_010_build_xlsx_produces_valid_package() {
    let bytes = build_xlsx(
        &[
            vec!["runId".into(), "name".into()],
            vec!["r1".into(), "任务".into()],
        ],
        &[vec!["op".into()], vec!["op_a".into()]],
    )
    .unwrap();
    let files = unzip_b64(&b64_encode(&bytes)).unwrap();
    for need in [
        "[Content_Types].xml",
        "xl/workbook.xml",
        "xl/worksheets/sheet1.xml",
        "xl/worksheets/sheet2.xml",
    ] {
        assert!(files.contains_key(need), "缺少部件 {}", need);
    }
    let s1 = String::from_utf8(files["xl/worksheets/sheet1.xml"].clone()).unwrap();
    assert!(
        s1.contains("运行历史") == false && s1.contains("任务"),
        "sheet1 含数据行（中文）"
    );
}

/// UT-io-011: 空表（仅表头）不 panic，仍产出合法 worksheet
#[test]
fn ut_011_build_xlsx_empty_rows_ok() {
    let bytes = build_xlsx(&[vec!["h".into()]], &[]).unwrap();
    assert!(bytes.len() > 0);
    let files = unzip_b64(&b64_encode(&bytes)).unwrap();
    let s2 = String::from_utf8(files["xl/worksheets/sheet2.xml"].clone()).unwrap();
    assert!(s2.contains("<sheetData>"), "空 sheet 仍有骨架");
}
