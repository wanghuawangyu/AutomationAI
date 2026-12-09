// 管理列表统一分页契约：只认 page/pageSize，默认 1/10，上限 1000。
use serde_json::{json, Value};
use std::collections::HashMap;

pub const OPTIONS_PAGE_SIZE: i64 = 1000;
pub const MAX_PAGE_SIZE: i64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageQuery {
    pub page: i64,
    pub page_size: i64,
}

impl PageQuery {
    /// 统一计算 LIMIT/OFFSET，溢出返回 VALIDATION_ERROR。
    pub fn offset(&self) -> Result<i64, String> {
        let base = self
            .page
            .checked_sub(1)
            .and_then(|v| v.checked_mul(self.page_size))
            .ok_or_else(|| "page/pageSize 组合过大，offset 溢出".to_string())?;
        Ok(base)
    }
}

fn parse_positive(raw: Option<&String>, name: &str, default: i64) -> Result<i64, String> {
    let Some(s) = raw else { return Ok(default) };
    let s = s.trim();
    if s.is_empty() {
        return Ok(default);
    }
    let n = s
        .parse::<i64>()
        .map_err(|_| format!("{} 必须为整数", name))?;
    if n < 1 {
        return Err(format!("{} 必须为 ≥1 的整数", name));
    }
    Ok(n)
}

/// 解析管理列表分页参数。只读取 `pageSize`，不兼容旧 `page_size`。
pub fn parse_page_query(
    q: &HashMap<String, String>,
    default_page_size: i64,
) -> Result<PageQuery, String> {
    let page = parse_positive(q.get("page"), "page", 1)?;
    let page_size = parse_positive(q.get("pageSize"), "pageSize", default_page_size)?;
    if page_size > MAX_PAGE_SIZE {
        return Err(format!("pageSize 必须为 1~{} 的整数", MAX_PAGE_SIZE));
    }
    let pq = PageQuery { page, page_size };
    pq.offset()?;
    Ok(pq)
}

/// 解析 options 分页参数（默认 1000，仍受统一上限约束）。
pub fn parse_options_query(q: &HashMap<String, String>) -> Result<PageQuery, String> {
    parse_page_query(q, OPTIONS_PAGE_SIZE)
}

pub fn page_json(items: Vec<Value>, total: i64, pq: PageQuery) -> Value {
    json!({
        "items": items,
        "total": total,
        "page": pq.page,
        "pageSize": pq.page_size
    })
}

#[cfg(test)]
#[path = "../tests/api/paging.rs"]
mod tests;
