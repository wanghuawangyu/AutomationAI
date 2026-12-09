// Client / OP / Workflow / Job 通用命令实现。
use crate::cli::error::{CliError, CliResult};
use crate::cli::http::ApiClient;
use crate::cli::output::{self, Format};
use crate::cli::resolve::{list_items, resolve_entity};
use crate::cli::snapshot::{self, Kind};
use crate::cli::{
    page_items, ClientCmd, EntityExportArgs, EntityGetArgs, EntityImportArgs,
    GlobalArgs, IdArg, JobCmd, OpCmd, RunEntityArgs, WorkflowCmd,
};
use crate::fsutil;
use crate::util;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

struct EntityDef {
    kind: Kind,
    label: &'static str,
    list_path: &'static str,
    id_key: &'static str,
    name_key: &'static str,
}

const CLIENT: EntityDef = EntityDef {
    kind: Kind::Client,
    label: "Client",
    list_path: "/api/clients",
    id_key: "clientId",
    name_key: "name",
};
const OP: EntityDef = EntityDef {
    kind: Kind::Op,
    label: "OP",
    list_path: "/api/ops",
    id_key: "opId",
    name_key: "name",
};
const WORKFLOW: EntityDef = EntityDef {
    kind: Kind::Workflow,
    label: "Workflow",
    list_path: "/api/workflows",
    id_key: "workflowId",
    name_key: "name",
};
const JOB: EntityDef = EntityDef {
    kind: Kind::Job,
    label: "Job",
    list_path: "/api/jobs",
    id_key: "jobId",
    name_key: "name",
};

pub async fn client(global: &GlobalArgs, cmd: ClientCmd) -> CliResult<()> {
    match cmd {
        ClientCmd::List(a) => list(global, &CLIENT, a).await,
        ClientCmd::Get(a) => get(global, &CLIENT, a).await,
        ClientCmd::Import(a) => import(global, &CLIENT, a).await,
        ClientCmd::Export(a) => export(global, &CLIENT, a).await,
    }
}

pub async fn op(global: &GlobalArgs, cmd: OpCmd) -> CliResult<()> {
    match cmd {
        OpCmd::List(a) => list(global, &OP, a).await,
        OpCmd::Get(a) => get(global, &OP, a).await,
        OpCmd::Run(a) => {
            let client = a
                .client
                .as_deref()
                .ok_or_else(|| CliError::usage("op run 必须提供 --client"))?;
            let api = api(global)?;
            let client_id = resolve_entity(&api, &run_dir(global), Kind::Client, CLIENT.list_path, CLIENT.id_key, CLIENT.name_key, client).await?;
            let op_id = resolve_entity(&api, &run_dir(global), OP.kind, OP.list_path, OP.id_key, OP.name_key, &a.id).await?;
            let mut body = json!({"clientId": client_id, "inputs": crate::cli::run_inputs(a.inputs.as_deref(), a.inputs_file.as_deref())?});
            if let Some(w) = a.workspace.as_deref() {
                body["workspace"] = json!(w);
            }
            execute(&api, &format!("/api/ops/{}/execute", op_id), body, a.wait).await
        }
        OpCmd::Import(a) => import(global, &OP, a).await,
        OpCmd::Export(a) => export(global, &OP, a).await,
    }
}

pub async fn workflow(global: &GlobalArgs, cmd: WorkflowCmd) -> CliResult<()> {
    match cmd {
        WorkflowCmd::List(a) => list(global, &WORKFLOW, a).await,
        WorkflowCmd::Get(a) => get(global, &WORKFLOW, a).await,
        WorkflowCmd::Run(a) => {
            if a.client.is_some() {
                return Err(CliError::usage("workflow run 不支持 --client"));
            }
            run_target(global, &WORKFLOW, a, "/api/workflows/{}/execute").await
        }
        WorkflowCmd::Import(a) => import(global, &WORKFLOW, a).await,
        WorkflowCmd::Export(a) => export(global, &WORKFLOW, a).await,
    }
}

pub async fn job(global: &GlobalArgs, cmd: JobCmd) -> CliResult<()> {
    match cmd {
        JobCmd::List(a) => list(global, &JOB, a).await,
        JobCmd::Get(a) => get(global, &JOB, a).await,
        JobCmd::Run(a) => {
            if a.client.is_some() || a.inputs.is_some() || a.inputs_file.is_some() || a.workspace.is_some() {
                return Err(CliError::usage("job run 只支持 --wait"));
            }
            let api = api(global)?;
            let id = resolve_entity(&api, &run_dir(global), JOB.kind, JOB.list_path, JOB.id_key, JOB.name_key, &a.id).await?;
            execute(&api, &format!("/api/jobs/{}/run", id), json!({}), a.wait).await
        }
        JobCmd::Enable(a) => toggle(global, &JOB, a, true).await,
        JobCmd::Disable(a) => toggle(global, &JOB, a, false).await,
        JobCmd::Import(a) => import(global, &JOB, a).await,
        JobCmd::Export(a) => export(global, &JOB, a).await,
    }
}

fn api(global: &GlobalArgs) -> CliResult<ApiClient> {
    ApiClient::new(super::super::base_url(global, false)?)
}

fn run_dir(global: &GlobalArgs) -> std::path::PathBuf {
    super::super::run_dir(global)
}

async fn list(global: &GlobalArgs, def: &EntityDef, args: crate::cli::ListArgs) -> CliResult<()> {
    let api = api(global)?;
    let dir = run_dir(global);
    let kind = def.kind;
    let lock = snapshot::acquire(&dir, kind)?;
    let items = list_items(&api, def.list_path).await?;
    let filtered = crate::cli::filter_items(items, &args.keyword);
    let total = filtered.len();
    let paginate = args.page.is_some() || args.page_size.is_some();
    let page = args.page.unwrap_or(1);
    let page_size = args.page_size.unwrap_or(10);
    let rows_all = if paginate {
        page_items(filtered.clone(), page, page_size)
    } else {
        filtered.clone()
    };
    let start = if paginate { (page - 1) * page_size } else { 0 };
    let filters = json!({"keyword": args.keyword});
    snapshot::save(&dir, kind, api.base(), filters, &filtered, def.id_key, def.name_key)?;

    let text = if let Some(fmt) = args.format {
        let mut out = Vec::with_capacity(rows_all.len());
        for (i, v) in rows_all.iter().enumerate() {
            let mut item = v.clone();
            item["index"] = json!(start + i as u32 + 1);
            out.push(item);
        }
        let page_json = json!({"kind": kind.as_str(), "total": total, "items": out});
        output::render_value(&page_json, Format::from(fmt))?
    } else {
        let mut text = if paginate {
            format!("共 {} 项，第 {} 页，每页 {} 项\n", total, page, page_size)
        } else {
            format!("共 {} 项\n", total)
        };
        let (headers, rows) = match kind {
            Kind::Client => (
                vec!["序号", "名称", "类型", "描述"],
                rows_all
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        vec![
                            (start + i as u32 + 1).to_string(),
                            output::s(v, "name"),
                            output::s(v, "type"),
                            output::s(v, "description"),
                        ]
                    })
                    .collect::<Vec<_>>(),
            ),
            Kind::Op => (
                vec!["序号", "名称", "版本", "类型", "描述"],
                rows_all
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        vec![
                            (start + i as u32 + 1).to_string(),
                            output::s(v, "name"),
                            output::s(v, "version"),
                            output::s(v, "type"),
                            output::s(v, "description"),
                        ]
                    })
                    .collect::<Vec<_>>(),
            ),
            Kind::Workflow => (
                vec!["序号", "名称", "版本", "节点数", "需更新", "描述"],
                rows_all
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        vec![
                            (start + i as u32 + 1).to_string(),
                            output::s(v, "name"),
                            output::s(v, "version"),
                            output::i(v, "nodeCount"),
                            output::b(v, "needsUpdate"),
                            output::s(v, "description"),
                        ]
                    })
                    .collect::<Vec<_>>(),
            ),
            Kind::Job => (
                vec!["序号", "名称", "版本", "类型", "启用", "目标", "描述"],
                rows_all
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        vec![
                            (start + i as u32 + 1).to_string(),
                            output::s(v, "name"),
                            output::s(v, "version"),
                            output::s(v, "kind"),
                            output::b(v, "enabled"),
                            output::s(v, "targetName"),
                            output::s(v, "description"),
                        ]
                    })
                    .collect::<Vec<_>>(),
            ),
            Kind::Runs => unreachable!(),
        };
        text.push_str(&output::render_table(&headers, &rows));
        text
    };
    drop(lock);
    println!("{}", text);
    Ok(())
}

async fn get(global: &GlobalArgs, def: &EntityDef, args: EntityGetArgs) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_entity(&api, &run_dir(global), def.kind, def.list_path, def.id_key, def.name_key, &args.id).await?;
    let v = api.get(&format!("{}/{}", def.list_path, id)).await?;
    output::print_value(&v, Format::from(args.format))
}

async fn toggle(global: &GlobalArgs, def: &EntityDef, args: IdArg, enable: bool) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_entity(&api, &run_dir(global), def.kind, def.list_path, def.id_key, def.name_key, &args.id).await?;
    let action = if enable { "enable" } else { "disable" };
    let v = api.post(&format!("{}/{}/{}", def.list_path, id, action), json!({})).await?;
    output::print_value(&v, Format::Json)
}

async fn import(global: &GlobalArgs, def: &EntityDef, args: EntityImportArgs) -> CliResult<()> {
    let path = Path::new(&args.file);
    if !fsutil::is_absolute_path(&args.file) {
        return Err(CliError::usage("导入文件必须使用完整路径"));
    }
    let bytes = std::fs::read(path).map_err(|e| CliError::io(format!("读取导入文件失败: {}", e)))?;
    let body = match def.kind {
        Kind::Client | Kind::Op => {
            let text = String::from_utf8(bytes)
                .map_err(|e| CliError::usage(format!("YAML 文件不是 UTF-8: {}", e)))?;
            json!({ "yaml": text })
        }
        Kind::Workflow | Kind::Job => json!({ "zip": util::b64_encode(&bytes) }),
        Kind::Runs => return Err(CliError::usage("runs 不支持导入")),
    };
    let api = api(global)?;
    let v = api.post(&format!("{}/import", def.list_path), body).await?;
    output::print_value(&v, Format::Json)
}

async fn export(global: &GlobalArgs, def: &EntityDef, args: EntityExportArgs) -> CliResult<()> {
    if !fsutil::is_absolute_path(&args.output) {
        return Err(CliError::usage("导出路径必须使用完整路径"));
    }
    let out = Path::new(&args.output);
    if out.exists() && !args.force {
        return Err(CliError::conflict(format!("文件已存在，使用 --force 覆盖: {}", args.output)));
    }
    let api = api(global)?;
    let id = resolve_entity(&api, &run_dir(global), def.kind, def.list_path, def.id_key, def.name_key, &args.id).await?;
    let v = api.post(&format!("{}/{}/export", def.list_path, id), json!({})).await?;
    let (content, is_b64) = match def.kind {
        Kind::Client | Kind::Op => (
            v["yaml"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
                .ok_or_else(|| CliError::general("导出接口未返回 yaml 内容"))?,
            false,
        ),
        Kind::Workflow | Kind::Job => (
            v["zip"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
                .ok_or_else(|| CliError::general("导出接口未返回 zip 内容"))?,
            true,
        ),
        Kind::Runs => return Err(CliError::usage("runs 导出请使用 runs export")),
    };
    let bytes = if is_b64 {
        util::b64_decode(&content).ok_or_else(|| CliError::general("导出内容不是合法 Base64"))?
    } else {
        content.into_bytes()
    };
    fsutil::ensure_parent(out)?;
    fsutil::write_atomic(out, &bytes)?;
    output::print_value(&json!({"filePath": args.output}), Format::Json)
}

async fn run_target(global: &GlobalArgs, def: &EntityDef, args: RunEntityArgs, path_tpl: &str) -> CliResult<()> {
    let api = api(global)?;
    let id = resolve_entity(&api, &run_dir(global), def.kind, def.list_path, def.id_key, def.name_key, &args.id).await?;
    let mut body = json!({"inputs": crate::cli::run_inputs(args.inputs.as_deref(), args.inputs_file.as_deref())?});
    if let Some(w) = args.workspace.as_deref() {
        body["workspace"] = json!(w);
    }
    execute(&api, &path_tpl.replace("{}", &id), body, args.wait).await
}

async fn execute(api: &ApiClient, path: &str, body: Value, wait: bool) -> CliResult<()> {
    let v = api.post(path, body).await?;
    let run_id = v["runId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CliError::general("执行接口未返回 runId"))?
        .to_string();
    if !wait {
        output::print_value(&json!({"runId": run_id}), Format::Json)?;
        return Ok(());
    }
    wait_run(api, &run_id).await
}

pub async fn wait_run(api: &ApiClient, run_id: &str) -> CliResult<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30 * 60);
    loop {
        if std::time::Instant::now() >= deadline {
            return Err(CliError::wait_failed(format!("等待 Run {} 超时（30 分钟）", run_id)));
        }
        let st = api.get(&format!("/api/runs/{}/status", run_id)).await?;
        let status = st["status"].as_str().unwrap_or("");
        if matches!(status, "success" | "failed" | "timeout" | "cancelled") {
            let run = api.get(&format!("/api/runs/{}", run_id)).await?;
            output::print_value(&run, Format::Json)?;
            return if status == "success" {
                Ok(())
            } else {
                Err(CliError::wait_failed(format!("Run {} 结束状态: {}", run_id, status)))
            };
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
