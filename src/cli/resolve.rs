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

pub const SNAPSHOT_PAGE_SIZE: u32 = 1000;

/// 以 1000 条/页循环拉取筛选结果，保留“序号基于筛选结果”的快照语义。
pub async fn fetch_all_pages(
    api: &ApiClient,
    path: &str,
    filters: &[(String, String)],
) -> CliResult<(Vec<Value>, i64)> {
    let mut all: Vec<Value> = Vec::new();
    let mut page: u32 = 1;
    let mut total: i64 = 0;
    loop {
        let mut params: Vec<(&str, String)> = filters
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        params.push(("page", page.to_string()));
        params.push(("pageSize", SNAPSHOT_PAGE_SIZE.to_string()));
        let v = api.get_query(path, &params).await?;
        let items = v["items"]
            .as_array()
            .cloned()
            .ok_or_else(|| CliError::general(format!("接口 {} 未返回 items 数组", path)))?;
        let page_size = v["pageSize"].as_i64().unwrap_or(SNAPSHOT_PAGE_SIZE as i64);
        if items.len() as i64 > page_size {
            return Err(CliError::general(format!(
                "接口违约：{} 返回 {} 条，超过 pageSize {}",
                path,
                items.len(),
                page_size
            )));
        }
        let page_total = v["total"].as_i64().unwrap_or(0);
        if page == 1 {
            total = page_total;
        } else if page_total != total {
            return Err(CliError::general(format!(
                "接口违约：{} 翻页期间 total 从 {} 变为 {}",
                path, total, page_total
            )));
        }
        all.extend(items);
        if all.len() as i64 >= total || total == 0 {
            break;
        }
        if page >= 100_000 {
            return Err(CliError::general(format!("{} 翻页次数异常", path)));
        }
        page += 1;
    }
    if all.len() as i64 != total {
        return Err(CliError::general(format!(
            "接口违约：{} 累计 {} 条与 total {} 不一致",
            path,
            all.len(),
            total
        )));
    }
    Ok((all, total))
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
    if snapshot::is_id(arg) {
        return Ok(arg.to_string());
    }
    // 快照优先：同一轮 list 内的名称解析不产生额外请求。
    if let Ok(snap) = snapshot::load(run_dir, kind, api.base()) {
        let hits: Vec<&snapshot::SnapshotItem> = snap
            .items
            .iter()
            .filter(|i| i.name == arg)
            .collect();
        if hits.len() == 1 {
            return Ok(hits[0].id.clone());
        }
        if hits.len() > 1 {
            return Err(CliError::validation(format!(
                "{} 名称不唯一，请使用 ID 或 list 序号: {}",
                kind.as_str(),
                arg
            )));
        }
    }
    let options_path = format!("{}/options", list_path);
    let v = api
        .get_query(
            &options_path,
            &[("keyword", arg.to_string()), ("pageSize", "1000".to_string())],
        )
        .await?;
    let items = v["items"].as_array().cloned().unwrap_or_default();
    let total = v["total"].as_i64().unwrap_or(items.len() as i64);
    if total > items.len() as i64 {
        return Err(CliError::validation(format!(
            "{} 匹配结果超过 1000 条，请输入更精确的名称或使用 ID",
            kind.as_str()
        )));
    }
    let matches: Vec<&Value> = items
        .iter()
        .filter(|i| i[name_key].as_str() == Some(arg))
        .collect();
    match matches.len() {
        1 => Ok(matches[0][id_key].as_str().unwrap_or("").to_string()),
        0 => Err(CliError::not_found(format!("{} 不存在: {}", kind.as_str(), arg))),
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
