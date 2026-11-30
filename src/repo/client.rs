// clients 表：Client 定义（如何调用 CLI）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


pub fn client_json(row: &Row) -> Value {
    let m = q_map(row, &["client_id", "name", "description", "type", "command", "args_template", "input_mode", "output_mode", "output_json_path", "exit_code_success", "binary_path", "created_at_ms", "updated_at_ms"]);
    json!({
        "clientId": m["client_id"], "name": m["name"], "description": m["description"],
        "type": m["type"], "command": m["command"], "argsTemplate": m["args_template"],
        "inputMode": m["input_mode"], "outputMode": m["output_mode"], "outputJsonPath": m["output_json_path"],
        "exitCodeSuccess": m["exit_code_success"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "binaryPath": m["binary_path"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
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
    conn.execute(
        "INSERT INTO clients(client_id,name,description,type,command,args_template,input_mode,output_mode,output_json_path,exit_code_success,binary_path,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![id, stx(&c["name"]), txt(&c["description"]), stx(&c["type"]), txt(&c["command"]), txt(&c["argsTemplate"]),
                txt(&c["inputMode"]), txt(&c["outputMode"]), txt(&c["outputJsonPath"]),
                exit_codes, txt(&c["binaryPath"]), now, now],
    ).unwrap();
}

#[cfg(test)]
#[path = "../tests/repo/client.rs"]
mod tests;
