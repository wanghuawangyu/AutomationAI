// CLI 输出层：表格 / JSON / YAML、时间与耗时。
use super::error::{CliError, CliResult};
use chrono::{Local, TimeZone};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Table,
    Json,
    Yaml,
}

pub fn print_value(v: &Value, format: Format) -> CliResult<()> {
    println!("{}", render_value(v, format)?);
    Ok(())
}

pub fn render_value(v: &Value, format: Format) -> CliResult<String> {
    match format {
        Format::Json | Format::Table => {
            serde_json::to_string_pretty(v).map_err(|e| CliError::general(e.to_string()))
        }
        Format::Yaml => serde_yaml::to_string(v).map_err(|e| CliError::general(e.to_string())),
    }
}

pub fn print_table(headers: &[&str], rows: &[Vec<String>]) {
    println!("{}", render_table(headers, rows));
}

pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| display_width(h)).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(display_width(cell));
            }
        }
    }
    let line = |cells: &[String]| {
        let mut s = String::new();
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                s.push_str("  ");
            }
            s.push_str(cell);
            let pad = widths[i].saturating_sub(display_width(cell));
            s.push_str(&" ".repeat(pad));
        }
        s.trim_end().to_string()
    };
    let head: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
    let mut lines = vec![
        line(&head),
        widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join("  "),
    ];
    for row in rows {
        lines.push(line(row));
    }
    lines.join("\n")
}

fn display_width(s: &str) -> usize {
    s.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6)
}

pub fn s(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::Null => "-".to_string(),
        Value::String(x) if x.is_empty() => "-".to_string(),
        Value::String(x) => x.clone(),
        other => other.to_string(),
    }
}

pub fn opt_s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("-").to_string()
}

pub fn i(v: &Value, key: &str) -> String {
    v[key].as_i64().map(|x| x.to_string()).unwrap_or_else(|| "-".to_string())
}

pub fn num(v: &Value, key: &str) -> i64 {
    v[key]
        .as_i64()
        .or_else(|| v[key].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

pub fn b(v: &Value, key: &str) -> String {
    match v[key].as_bool() {
        Some(true) => "是".into(),
        Some(false) => "否".into(),
        None => "-".into(),
    }
}

pub fn fmt_time(ms: i64) -> String {
    if ms <= 0 {
        return "-".into();
    }
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "-".into())
}

pub fn fmt_duration(ms: i64) -> String {
    if ms < 0 {
        return "-".into();
    }
    if ms < 1000 {
        return format!("{}ms", ms);
    }
    let secs = ms / 1000;
    if secs < 60 {
        return format!("{}.{}s", secs, (ms % 1000) / 100);
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{}m{}s", mins, secs % 60);
    }
    format!("{}h{}m", mins / 60, mins % 60)
}
