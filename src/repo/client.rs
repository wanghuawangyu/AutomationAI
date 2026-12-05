// clients 表：Client 定义（如何调用 CLI）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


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
