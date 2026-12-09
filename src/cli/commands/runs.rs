// runs 子命令：列表、详情、重跑、终止、导出。
use crate::cli::commands::entity::wait_run;
use crate::cli::error::{CliError, CliResult};
use crate::cli::http::ApiClient;
use crate::cli::output::{self, Format};
use crate::cli::resolve::{fetch_all_pages, resolve_run};
use crate::cli::snapshot::{self, Kind};
use crate::cli::{GlobalArgs, RunsCmd, RunsExportArgs, RunsGetArgs, RunsListArgs, RunsRerunArgs, RunsTerminateArgs};
use crate::fsutil;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::Path;

pub async fn dispatch(global: &GlobalArgs, cmd: RunsCmd) -> CliResult<()> {
    match cmd {
        RunsCmd::List(a) => list(global, a).await,
        RunsCmd::Get(a) => get(global, a).await,
        RunsCmd::Rerun(a) => rerun(global, a).await,
        RunsCmd::Terminate(a) => terminate(global, a).await,
        RunsCmd::Export(a) => export(global, a).await,
    }
}

fn api(global: &GlobalArgs) -> CliResult<ApiClient> {
    ApiClient::new(super::super::base_url(global, false)?)
}

fn num(v: &Value, key: &str) -> i64 {
    v[key]
        .as_i64()
        .or_else(|| v[key].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

fn filters_json(a: &RunsListArgs) -> Value {
    let mut m = serde_json::Map::new();
    let mut put = |k: &str, v: &Option<String>| {
        if let Some(s) = v.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            m.insert(k.to_string(), json!(s));
        }
    };
    put("status", &a.status);
    put("triggeredBy", &a.triggered_by);
    put("targetKind", &a.target_kind);
    put("jobKind", &a.job_kind);
    put("timeRange", &a.time_range);
    put("workspace", &a.workspace);
    put("version", &a.version);
    put("keyword", &a.keyword);
    Value::Object(m)
}

async fn list(global: &GlobalArgs, a: RunsListArgs) -> CliResult<()> {
    let api = api(global)?;
    let dir = super::super::run_dir(global);
    let lock = snapshot::acquire(&dir, Kind::Runs)?;
    let filters_vec: Vec<(String, String)> = filters_json(&a)
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default();
    let (filtered, total) = fetch_all_pages(&api, "/api/runs", &filters_vec).await?;
    snapshot::save(&dir, Kind::Runs, api.base(), filters_json(&a), &filtered, total, "runId", "name")?;
    let page_size = a.page_size;
    let page_no = if a.all { 1 } else { a.page };
    let page_items = if a.all {
        filtered
    } else {
        crate::cli::page_items(filtered, page_no, page_size)
    };
    let start = if a.all { 0 } else { (page_no - 1) * page_size };

    let text = if let Some(fmt) = a.format {
        let mut out = Vec::with_capacity(page_items.len());
        for (i, v) in page_items.iter().enumerate() {
            let mut item = v.clone();
            item["index"] = json!(start + i as u32 + 1);
            out.push(item);
        }
        let page = json!({"kind": "runs", "total": total, "page": page_no, "pageSize": page_size, "items": out});
        output::render_value(&page, Format::from(fmt))?
    } else {
        let rows = page_items
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let kind = v["target"]["kind"].as_str().unwrap_or("-");
                vec![
                    (start + i as u32 + 1).to_string(),
                    output::s(v, "runId"),
                    output::s(v, "name"),
                    kind.to_string(),
                    output::s(v, "status"),
                    output::s(v, "triggeredBy"),
                    output::fmt_time(num(v, "startedAtMs")),
                    output::fmt_duration(num(v, "durationMs")),
                ]
            })
            .collect::<Vec<_>>();
        let head = if a.all {
            format!("共 {} 项（全部）\n", total)
        } else {
            format!("共 {} 项，第 {} 页，每页 {} 项\n", total, page_no, page_size)
        };
        format!(
            "{}{}",
            head,
            output::render_table(
                &["序号", "RunID", "名称", "目标类型", "状态", "触发方式", "开始时间", "耗时"],
                &rows
            )
        )
    };
    drop(lock);
    println!("{}", text);
    Ok(())
}

async fn get(global: &GlobalArgs, a: RunsGetArgs) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_run(&api, &super::super::run_dir(global), &a.id).await?;
    let run = api.get(&format!("/api/runs/{}", id)).await?;
    match a.node.as_deref().filter(|s| !s.is_empty()) {
        None => output::print_value(&run, Format::from(a.format)),
        Some(step) => {
            let exists = run["steps"]
                .as_array()
                .map(|a| a.iter().any(|s| s["stepId"].as_str() == Some(step)))
                .unwrap_or(false);
            if !exists {
                return Err(CliError::not_found(format!("Run {} 不包含节点 {}", id, step)));
            }
            let records = api.get(&format!("/api/runs/{}/steps/{}", id, step)).await?;
            output::print_value(&json!({"runId": id, "step": step, "records": records}), Format::from(a.format))
        }
    }
}

async fn rerun(global: &GlobalArgs, a: RunsRerunArgs) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_run(&api, &super::super::run_dir(global), &a.id).await?;
    let v = api.post(&format!("/api/runs/{}/rerun", id), json!({})).await?;
    let run_id = v["runId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CliError::general("重跑接口未返回 runId"))?
        .to_string();
    if !a.wait {
        output::print_value(&json!({"runId": run_id}), Format::Json)?;
        return Ok(());
    }
    wait_run(&api, &run_id).await
}

async fn terminate(global: &GlobalArgs, a: RunsTerminateArgs) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_run(&api, &super::super::run_dir(global), &a.id).await?;
    if !a.force && !a.yes {
        if !std::io::stdin().is_terminal() {
            return Err(CliError::usage("非交互终端执行普通终止必须传 --yes，或使用 --force"));
        }
        let run = api.get(&format!("/api/runs/{}", id)).await?;
        print!(
            "确认终止 Run {}（{}，{}）？输入 YES 继续: ",
            id,
            output::s(&run, "name"),
            output::s(&run, "status")
        );
        std::io::stdout().flush().ok();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|e| CliError::io(e.to_string()))?;
        if line.trim() != "YES" {
            return Err(CliError::usage("未确认终止，已取消"));
        }
    }
    let v = api.post(&format!("/api/runs/{}/terminate", id), json!({"force": a.force})).await?;
    output::print_value(&v, Format::Json)
}

async fn export(global: &GlobalArgs, a: RunsExportArgs) -> CliResult<()> {
    if !fsutil::is_absolute_path(&a.output) {
        return Err(CliError::usage("导出路径必须使用完整路径"));
    }
    let out = Path::new(&a.output);
    if out.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("xlsx")) != Some(true) {
        return Err(CliError::usage("--output 必须是 .xlsx 完整文件路径"));
    }
    if out.exists() && !a.force {
        return Err(CliError::conflict(format!("文件已存在，使用 --force 覆盖: {}", a.output)));
    }
    let parent = out.parent().ok_or_else(|| CliError::usage("导出路径缺少父目录"))?;
    let file_name = out.file_name().and_then(|s| s.to_str()).ok_or_else(|| CliError::usage("导出路径缺少文件名"))?;
    let mut filters = BTreeMap::new();
    if let Value::Object(m) = filters_json(&a.filters) {
        for (k, v) in m {
            filters.insert(k, v);
        }
    }
    let body = json!({"filters": filters, "filePath": parent.to_string_lossy(), "fileName": file_name});
    let api = api(global)?;
    let v = api.post("/api/runs/export", body).await?;
    output::print_value(&v, Format::Json)?;
    if !api.base().contains("127.0.0.1") && !api.base().contains("localhost") {
        eprintln!("提示：当前连接远程实例，XLSX 文件写在后端机器 {}", parent.display());
    }
    Ok(())
}
