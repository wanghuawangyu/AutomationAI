// clients 表：Client 定义（如何调用 CLI）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
use super::{order_by_mapped_sql, parse_sort, ListSort, SqlFilter};
use rusqlite::{params, params_from_iter, Connection, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::HashMap;

const CLIENT_SORT_MAPPING: &[(&str, &str)] = &[
    ("createdAt", "created_at_ms"),
    ("name", "name"),
    ("updatedAt", "updated_at_ms"),
];

pub fn parse_client_sort(q: &HashMap<String, String>) -> Result<ListSort, String> {
    parse_sort(q, &["createdAt", "name", "updatedAt"], "createdAt")
}

#[derive(Debug, Default, Clone)]
pub struct ClientFilter {
    pub keyword: Option<String>,
    pub client_type: Option<String>,
}

impl ClientFilter {
    pub fn from_query(q: &std::collections::HashMap<String, String>) -> Self {
        Self {
            keyword: q.get("keyword").cloned(),
            client_type: q.get("type").cloned(),
        }
    }

    fn sql_filter(&self) -> SqlFilter {
        let mut f = SqlFilter::new();
        f.keyword(&["name", "type", "binary_path"], self.keyword.as_deref());
        f.eq("type", self.client_type.as_deref());
        f
    }
}

fn page_client_rows(
    conn: &Connection,
    filter: &SqlFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> rusqlite::Result<Vec<Value>> {
    let order = order_by_mapped_sql(sort, CLIENT_SORT_MAPPING, "client_id");
    let sql = format!(
        "SELECT * FROM clients WHERE {} ORDER BY {} LIMIT ? OFFSET ?",
        filter.where_sql(),
        order
    );
    let mut st = conn.prepare(&sql)?;
    let mut params: Vec<rusqlite::types::Value> = filter.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let rows = st.query_map(params_from_iter(params.iter()), |r| Ok(client_json(r)))?;
    Ok(rows.filter_map(|x| x.ok()).collect())
}

/// 管理列表后端分页：同一读事务内 COUNT + 当前页。
pub fn list_clients_page(
    conn: &Connection,
    filter: &ClientFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("SELECT COUNT(*) FROM clients WHERE {}", f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let items =
        page_client_rows(&tx, &f, sort, page_size, offset).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

/// options 只返回选择所需字段，不读取大文本列。
pub fn list_clients_options(
    conn: &Connection,
    filter: &ClientFilter,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("SELECT COUNT(*) FROM clients WHERE {}", f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT client_id,name,type FROM clients WHERE {} ORDER BY created_at_ms DESC, client_id DESC LIMIT ? OFFSET ?",
        f.where_sql()
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| {
            let m = q_map(r, &["client_id", "name", "type"]);
            Ok(json!({"clientId": m["client_id"], "name": m["name"], "type": m["type"]}))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}


pub fn client_json(row: &Row) -> Value {
    let m = q_map(row, &["client_id", "name", "description", "type", "command", "args_template", "input_mode", "output_mode", "output_json_path", "exit_code_success", "binary_path", "client_env", "created_at_ms", "updated_at_ms"]);
    json!({
        "clientId": m["client_id"], "name": m["name"], "description": m["description"],
        "type": m["type"], "command": m["command"], "argsTemplate": m["args_template"],
        "inputMode": m["input_mode"], "outputMode": m["output_mode"], "outputJsonPath": m["output_json_path"],
        "exitCodeSuccess": m["exit_code_success"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "binaryPath": m["binary_path"],
        // client_env 以 JSON 数组文本存储，元素 {name, value}；非法/空值统一回 []（前端始终拿到数组）
        "clientEnv": env_array(m["client_env"].as_str()),
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}

/// client_env → 对外数组（元素 `{"name":"K","value":"V","description":""}`）。
/// 兼容历史写法：早期按 JSON 对象 `{"K":"V"}` 存的行读取时转成数组；元素也接受 `"K=V"` 字符串；
/// description 为变量说明，可空，历史数据缺该字段时补空串。
pub fn env_array(raw: Option<&str>) -> Value {
    let parsed: Option<Value> = raw.and_then(|s| serde_json::from_str::<Value>(s).ok());
    let items: Vec<Value> = match parsed {
        Some(Value::Array(a)) => a.iter().filter_map(|e| match e {
            Value::Object(o) => {
                let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                if name.is_empty() { return None; }
                let value = o.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let description = o.get("description").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                Some(json!({"name": name, "value": value, "description": description}))
            }
            Value::String(s) => s.split_once('=').and_then(|(k, v)| {
                let k = k.trim();
                if k.is_empty() { None } else { Some(json!({"name": k, "value": v, "description": ""})) }
            }),
            _ => None,
        }).collect(),
        Some(Value::Object(m)) => m.iter()
            .filter(|(k, _)| !k.trim().is_empty())
            .map(|(k, v)| json!({"name": k.trim(), "value": v.as_str().unwrap_or(""), "description": ""}))
            .collect(),
        _ => Vec::new(),
    };
    Value::Array(items)
}

pub fn client_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM clients WHERE client_id=?1", params![id], |r| Ok(client_json(r))).ok()
}
pub fn client_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM clients WHERE name=?1", params![name], |r| Ok(client_json(r))).ok()
}
pub fn client_exists_name(conn: &Connection, name: &str) -> bool {
    conn.query_row("SELECT 1 FROM clients WHERE name=?1", params![name], |_| Ok(())).is_ok()
}
pub fn list_clients(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM clients ORDER BY created_at_ms DESC").unwrap();
    let rows: Vec<Value> = st.query_map([], |r| Ok(client_json(r))).unwrap().filter_map(|x| x.ok()).collect();
    rows
}

pub fn insert_client(conn: &Connection, c: &Value, id: &str, now: &str) {
    let exit_codes = if c["exitCodeSuccess"].is_array() { serde_json::to_string(&c["exitCodeSuccess"]).unwrap() } else { "[0]".to_string() };
    let client_env = env_text(&c["clientEnv"]);
    conn.execute(
        "INSERT INTO clients(client_id,name,description,type,command,args_template,input_mode,output_mode,output_json_path,exit_code_success,binary_path,client_env,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![id, stx(&c["name"]), txt(&c["description"]), stx(&c["type"]), txt(&c["command"]), txt(&c["argsTemplate"]),
                txt(&c["inputMode"]), txt(&c["outputMode"]), txt(&c["outputJsonPath"]),
                exit_codes, txt(&c["binaryPath"]), client_env, now, now],
    ).unwrap();
}

/// clientEnv（JSON 数组，元素 {name, value, description}）→ 落库文本（规范化后的数组）；非数组/缺失统一存 '[]'
pub fn env_text(v: &Value) -> String {
    serde_json::to_string(&env_array(Some(&v.to_string()))).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
#[path = "../tests/repo/client.rs"]
mod tests;
