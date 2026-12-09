// runs 子命令：列表、详情、重跑、终止、导出。
use crate::cli::commands::entity::wait_run;
use crate::cli::error::{CliError, CliResult};
use crate::cli::http::ApiClient;
use crate::cli::output::{self, Format};
use crate::cli::resolve::{list_items, resolve_run};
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

fn run_time(v: &Value) -> i64 {
    let started = num(v, "startedAtMs");
    if started > 0 { started } else { num(v, "createdAtMs") }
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

fn matches(v: &Value, a: &RunsListArgs) -> bool {
    let eq = |key: &str, want: &Option<String>| match want.as_deref().filter(|s| !s.is_empty()) {
        Some(w) => v[key].as_str() == Some(w),
        None => true,
    };
    if !eq("status", &a.status) || !eq("triggeredBy", &a.triggered_by) || !eq("jobKind", &a.job_kind) || !eq("workspace", &a.workspace) {
        return false;
    }
    if let Some(w) = a.target_kind.as_deref().filter(|s| !s.is_empty()) {
        if v["target"]["kind"].as_str() != Some(w) {
            return false;
        }
    }
    if let Some(w) = a.version.as_deref().filter(|s| !s.is_empty()) {
        match v["jobVersion"].as_i64() {
            Some(n) if n.to_string() == w => {}
            _ => return false,
        }
    }
    if let Some(w) = a.time_range.as_deref().filter(|s| !s.is_empty()) {
        let span = match w {
            "last_1h" => 3_600_000i64,
            "last_24h" => 86_400_000,
            "last_2d" => 172_800_000,
            "last_3d" => 259_200_000,
            "last_5d" => 432_000_000,
            "last_30d" => 2_592_000_000,
            _ => return false,
        };
        let t = num(v, "startedAtMs");
        if t <= 0 || crate::util::now_ms() - t > span {
            return false;
        }
    }
    if let Some(k) = a.keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let k = k.to_lowercase();
        let hay = [
            v["name"].as_str().unwrap_or(""),
            v["target"]["name"].as_str().unwrap_or(""),
        ]
        .join(" ")
        .to_lowercase();
        if !hay.contains(&k) {
            return false;
        }
    }
    true
}

async fn list(global: &GlobalArgs, a: RunsListArgs) -> CliResult<()> {
    let api = api(global)?;
    let dir = super::super::run_dir(global);
    let lock = snapshot::acquire(&dir, Kind::Runs)?;
    let all_items = list_items(&api, "/api/runs").await?;
    let mut filtered: Vec<Value> = all_items.into_iter().filter(|v| matches(v, &a)).collect();
    filtered.sort_by(|a, b| run_time(b).cmp(&run_time(a)));
    let total = filtered.len();
    snapshot::save(&dir, Kind::Runs, api.base(), filters_json(&a), &filtered, "runId", "name")?;
    let page_size = if a.all { total.max(1) as u32 } else { a.page_size };
    let page_no = if a.all { 1 } else { a.page };
    let page_items = crate::cli::page_items(filtered.clone(), page_no, page_size);
    let start = (page_no - 1) * page_size;

    let text = if let Some(fmt) = a.format {
        let mut out = Vec::with_capacity(page_items.len());
        for (i, v) in page_items.iter().enumerate() {
            let mut item = v.clone();
            item["index"] = json!(start + i as u32 + 1);
            out.push(item);
        }
        let page = json!({"kind": "runs", "total": total, "page": page_no, "page_size": page_size, "items": out});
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
        format!(
            "共 {} 项，第 {} 页，每页 {} 项\n{}",
            total,
            page_no,
            page_size,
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
