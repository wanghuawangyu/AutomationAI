// 轻量 SQL 过滤构造器：列表、options、Runs 导出共用同一套 WHERE 口径。
use rusqlite::types::Value;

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
