// IO：YAML 解析/导出、ZIP 解包/打包、极简 xlsx 生成（Sheet1 运行历史 / Sheet2 运行明细）
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{Cursor, Read as _, Write as _};

pub fn yaml_to_json(text: &str) -> Result<Value, String> {
    let yv: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| format!("YAML 解析失败: {}", e))?;
    serde_json::to_value(yv).map_err(|e| format!("YAML 转换失败: {}", e))
}

pub fn json_to_yaml(v: &Value) -> String {
    let yv: serde_yaml::Value = serde_json::from_value(v.clone()).unwrap_or(serde_yaml::Value::Null);
    serde_yaml::to_string(&yv).unwrap_or_default()
}

/// 解包 ZIP（base64）→ {path: bytes}
pub fn unzip_b64(b64: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let bytes = crate::util::b64_decode(b64).ok_or("zip base64 解码失败")?;
    let cur = Cursor::new(bytes);
    let mut ar = zip::ZipArchive::new(cur).map_err(|e| format!("ZIP 打开失败: {}", e))?;
    let mut out = BTreeMap::new();
    for i in 0..ar.len() {
        let mut f = ar.by_index(i).map_err(|e| format!("ZIP 读取失败: {}", e))?;
        if f.is_dir() { continue; }
        let name = f.name().to_string();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| format!("ZIP 解压失败: {}", e))?;
        out.insert(name, buf);
    }
    Ok(out)
}

/// 打包 ZIP（deflate）
pub fn zip_bytes(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut cur = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut cur);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            w.start_file(name.as_str(), opts).map_err(|e| format!("ZIP 写入失败: {}", e))?;
            w.write_all(data).map_err(|e| format!("ZIP 写入失败: {}", e))?;
        }
        w.finish().map_err(|e| format!("ZIP 收尾失败: {}", e))?;
    }
    Ok(cur.into_inner())
}

// ==================== 极简 xlsx（inlineStr；openpyxl 可读） ====================
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn col_name(idx: usize) -> String {
    // 0 → A
    let mut n = idx;
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 { break; }
        n = n / 26 - 1;
    }
    s
}

fn sheet_xml(rows: &[Vec<String>]) -> String {
    let mut sb = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>");
    for (ri, row) in rows.iter().enumerate() {
        sb.push_str(&format!("<row r=\"{}\">", ri + 1));
        for (ci, cell) in row.iter().enumerate() {
            let r = format!("{}{}", col_name(ci), ri + 1);
            if let Ok(num) = cell.parse::<f64>() {
                sb.push_str(&format!("<c r=\"{}\"><v>{}</v></c>", r, num));
            } else {
                sb.push_str(&format!("<c r=\"{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", r, xml_escape(cell)));
            }
        }
        sb.push_str("</row>");
    }
    sb.push_str("</sheetData></worksheet>");
    sb
}

/// 生成 xlsx（两个 sheet），返回字节
pub fn build_xlsx(sheet1_rows: &[Vec<String>], sheet2_rows: &[Vec<String>]) -> Result<Vec<u8>, String> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert("[Content_Types].xml".into(), String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#).into_bytes());
    files.insert("_rels/.rels".into(), String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#).into_bytes());
    files.insert("xl/workbook.xml".into(), String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="运行历史" sheetId="1" r:id="rId1"/><sheet name="运行明细" sheetId="2" r:id="rId2"/></sheets>
</workbook>"#).into_bytes());
    files.insert("xl/_rels/workbook.xml.rels".into(), String::from(r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#).into_bytes());
    files.insert("xl/worksheets/sheet1.xml".into(), sheet_xml(sheet1_rows).into_bytes());
    files.insert("xl/worksheets/sheet2.xml".into(), sheet_xml(sheet2_rows).into_bytes());
    zip_bytes(&files)
}

#[cfg(test)]
#[path = "tests/io.rs"]
mod tests;
