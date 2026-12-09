// 名称 / ID / 序号解析。
use super::error::{CliError, CliResult};
use super::http::ApiClient;
use super::snapshot::{self, Kind};
use serde_json::Value;
use std::path::Path;

pub async fn list_items(api: &ApiClient, path: &str) -> CliResult<Vec<Value>> {
    let v = api.get(path).await?;
    match v["items"].as_array() {
        Some(items) => Ok(items.clone()),
        None => Err(CliError::general(format!("接口 {} 未返回 items 数组", path))),
    }
}

pub async fn resolve_entity(
    api: &ApiClient,
    run_dir: &Path,
    kind: Kind,
    list_path: &str,
    id_key: &str,
    name_key: &str,
    arg: &str,
) -> CliResult<String> {
    if let Some(index) = snapshot::is_index(arg) {
        let item = snapshot::resolve_index(run_dir, kind, api.base(), index)?;
        return Ok(item.id);
    }
    let items = list_items(api, list_path).await?;
    let matches: Vec<&Value> = items
        .iter()
        .filter(|i| i[name_key].as_str() == Some(arg))
        .collect();
    match matches.len() {
        1 => Ok(matches[0][id_key].as_str().unwrap_or("").to_string()),
        0 => {
            if let Some(v) = items.iter().find(|i| i[id_key].as_str() == Some(arg)) {
                Ok(v[id_key].as_str().unwrap_or("").to_string())
            } else if snapshot::is_id(arg) {
                Ok(arg.to_string())
            } else {
                Err(CliError::not_found(format!("{} 不存在: {}", kind.as_str(), arg)))
            }
        }
        _ => Err(CliError::validation(format!(
            "{} 名称不唯一，请使用 ID 或 list 序号: {}",
            kind.as_str(),
            arg
        ))),
    }
}

pub async fn resolve_run(api: &ApiClient, run_dir: &Path, arg: &str) -> CliResult<String> {
    if let Some(index) = snapshot::is_index(arg) {
        let item = snapshot::resolve_index(run_dir, Kind::Runs, api.base(), index)?;
        return Ok(item.id);
    }
    if snapshot::is_id(arg) {
        return Ok(arg.to_string());
    }
    Err(CliError::usage(format!(
        "Run 引用必须是 32 位 ID 或 runs list 序号，不接受名称: {}",
        arg
    )))
}
