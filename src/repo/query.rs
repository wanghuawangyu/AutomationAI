// 轻量 SQL 过滤构造器：列表、options、Runs 导出共用同一套 WHERE 口径。
use rusqlite::types::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn as_sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListSort {
    pub field: String,
    pub direction: SortDirection,
}

impl ListSort {
    #[cfg(test)]
    pub fn default_for(field: &str) -> Self {
        Self {
            field: field.to_string(),
            direction: SortDirection::Desc,
        }
    }
}

/// 通用排序参数解析；各 repo 模块只需固定自己的字段白名单与默认字段。
pub fn parse_sort(
    q: &HashMap<String, String>,
    allowed: &[&str],
    default_field: &str,
) -> Result<ListSort, String> {
    let raw_field = q.get("sortBy").map(String::as_str).unwrap_or("").trim();
    let field = if raw_field.is_empty() { default_field } else { raw_field };
    if !allowed.contains(&field) {
        return Err(format!("sortBy 非法: {}", field));
    }
    let raw_order = q.get("sortOrder").map(String::as_str).unwrap_or("").trim();
    let direction = match raw_order {
        "" => SortDirection::Desc,
        "asc" => SortDirection::Asc,
        "desc" => SortDirection::Desc,
        other => return Err(format!("sortOrder 必须为 asc/desc，收到: {}", other)),
    };
    Ok(ListSort {
        field: field.to_string(),
        direction: if raw_field.is_empty() { SortDirection::Desc } else { direction },
    })
}

/// 生成稳定排序：空值最后，主排序方向与唯一键方向一致。
pub fn order_by_sql(expr: &str, direction: SortDirection, tiebreak: &str) -> String {
    let dir = direction.as_sql();
    format!(
        "CASE WHEN {} IS NULL THEN 1 ELSE 0 END ASC, {} {}, {} {}",
        expr, expr, dir, tiebreak, dir
    )
}

/// 非空列的排序：不带 NULL 兜底，便于命中对应表达式索引。
pub fn order_by_non_null_sql(expr: &str, direction: SortDirection, tiebreak: &str) -> String {
    let dir = direction.as_sql();
    format!("{} {}, {} {}", expr, dir, tiebreak, dir)
}

/// 从固定字段映射生成排序 SQL；请求字段已在解析阶段校验。
pub fn order_by_mapped_sql(
    sort: &ListSort,
    mapping: &[(&str, &str)],
    tiebreak: &str,
) -> String {
    let expr = mapping
        .iter()
        .find(|(field, _)| *field == sort.field)
        .map(|(_, expr)| *expr)
        .unwrap_or_else(|| mapping.first().map(|(_, expr)| *expr).unwrap_or("1"));
    order_by_sql(expr, sort.direction, tiebreak)
}

#[derive(Debug, Default, Clone)]
pub struct SqlFilter {
    pub clauses: Vec<String>,
    pub params: Vec<Value>,
}

impl SqlFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn eq(&mut self, col: &str, val: Option<&str>) {
        if let Some(v) = val.filter(|s| !s.trim().is_empty()) {
            self.clauses.push(format!("{} = ?", col));
            self.params.push(Value::Text(v.to_string()));
        }
    }

    /// 不区分大小写的包含匹配；每列独立绑定参数，避免 LIKE 通配符转义问题。
    pub fn keyword(&mut self, cols: &[&str], kw: Option<&str>) {
        let Some(kw) = kw.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let mut parts = Vec::with_capacity(cols.len());
        for col in cols {
            parts.push(format!(
                "instr(lower(COALESCE({}, '')), lower(?)) > 0",
                col
            ));
            self.params.push(Value::Text(kw.to_string()));
        }
        if !parts.is_empty() {
            self.clauses.push(format!("({})", parts.join(" OR ")));
        }
    }

    pub fn raw(&mut self, clause: impl Into<String>, params: Vec<Value>) {
        let clause = clause.into();
        if !clause.trim().is_empty() {
            self.clauses.push(clause);
            self.params.extend(params);
        }
    }

    pub fn where_sql(&self) -> String {
        if self.clauses.is_empty() {
            "1=1".to_string()
        } else {
            self.clauses.join(" AND ")
        }
    }
}

/// 解析布尔筛选：缺省/空串不过滤，true/false 精确，其他值报错。
pub fn parse_bool_param(raw: Option<&String>, name: &str) -> Result<Option<bool>, String> {
    let Some(s) = raw else { return Ok(None) };
    match s.trim() {
        "" => Ok(None),
        "true" => Ok(Some(true)),
        "false" => Ok(Some(false)),
        other => Err(format!("{} 必须为 true/false，收到: {}", name, other)),
    }
}

#[cfg(test)]
#[path = "../tests/repo/query.rs"]
mod tests;
