// CLI 入口与命令树。
pub mod commands;
pub mod error;
mod http;
mod output;
mod resolve;
mod snapshot;

pub use error::{CliError, CliResult};

use crate::fsutil;
use crate::instance;
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "ai-automation", version, about = "AI Automation 命令行管理工具", disable_help_subcommand = true,
    after_help = "示例:\n  ai-automation client list\n  ai-automation op run 1 --client local --workspace default --wait\n  ai-automation runs terminate 1 --force\n  ai-automation runs export --output C:\\exports\\runs.xlsx --status failed")]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct GlobalArgs {
    /// 运行目录；默认 ~/.ai-automation
    #[arg(short = 'c', long = "run-dir", global = true)]
    pub run_dir: Option<PathBuf>,
    /// 直接指定服务地址，优先于 daemon.json
    #[arg(long = "base-url", global = true)]
    pub base_url: Option<String>,
    /// 监听端口（仅 start / service）
    #[arg(long = "port", global = true)]
    pub port: Option<u16>,
    /// 监听地址（仅 start / service）
    #[arg(long = "host", global = true)]
    pub host: Option<String>,
    /// 静态目录（仅 start / service）
    #[arg(long = "static", global = true)]
    pub static_dir: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// 启动后台服务
    Start,
    /// 已移除的旧别名；仅用于给出迁移提示
    #[command(hide = true)]
    Run,
    /// 查看服务状态
    Status,
    /// 查看客户端/服务端版本
    Version,
    /// 管理 Client
    #[command(subcommand)]
    Client(ClientCmd),
    /// 管理 OP
    #[command(subcommand)]
    Op(OpCmd),
    /// 管理 Workflow
    #[command(subcommand)]
    Workflow(WorkflowCmd),
    /// 管理 Job
    #[command(subcommand)]
    Job(JobCmd),
    /// 运行历史
    #[command(subcommand)]
    Runs(RunsCmd),
    /// 安装 Windows 服务
    InstallService(ServiceInstallArgs),
    /// 卸载 Windows 服务
    UninstallService(ServiceNameArgs),
    /// Windows 服务入口（由 SCM 调用）
    Service(ServiceRunArgs),
}

#[derive(Args, Debug, Clone)]
pub struct ServiceInstallArgs {
    /// 绝对运行目录；默认 C:\ProgramData\ai-automation
    #[arg(short = 'c', long = "run-dir")]
    pub run_dir: Option<String>,
    /// Windows 服务名
    #[arg(long, default_value = "ai-automation")]
    pub name: String,
    /// 服务监听地址
    #[arg(long)]
    pub host: Option<String>,
    /// 服务监听端口
    #[arg(long)]
    pub port: Option<u16>,
}

#[derive(Args, Debug, Clone)]
pub struct ServiceNameArgs {
    /// Windows 服务名
    #[arg(long, default_value = "ai-automation")]
    pub name: String,
}

#[derive(Args, Debug, Clone)]
pub struct ServiceRunArgs {
    /// 绝对运行目录；默认 C:\ProgramData\ai-automation
    #[arg(short = 'c', long = "run-dir")]
    pub run_dir: Option<PathBuf>,
    /// Windows 服务名，必须与安装时一致
    #[arg(long, default_value = "ai-automation")]
    pub name: String,
    /// 服务监听地址
    #[arg(long)]
    pub host: Option<String>,
    /// 服务监听端口
    #[arg(long)]
    pub port: Option<u16>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct ListArgs {
    /// 按名称和描述做不区分大小写的包含筛选
    #[arg(long)]
    pub keyword: Option<String>,
    /// 页码，从 1 开始；仅在传入分页参数时生效
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub page: Option<u32>,
    /// 每页条数，范围 1..=1000；不传时分页参数则输出全部
    #[arg(long = "page-size", value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub page_size: Option<u32>,
    /// 以 JSON/YAML 输出列表，列表项带 index
    #[arg(long, value_enum)]
    pub format: Option<FormatArg>,
}

#[derive(Args, Debug, Clone)]
pub struct IdArg {
    /// 名称、32 位 ID 或上一次 list 的序号
    pub id: String,
}

#[derive(Args, Debug, Clone)]
pub struct EntityGetArgs {
    /// 名称、32 位 ID 或上一次 list 的序号
    pub id: String,
    /// 输出格式
    #[arg(long, value_enum, default_value_t = FormatArg::Json)]
    pub format: FormatArg,
}

#[derive(Args, Debug, Clone)]
pub struct EntityImportArgs {
    /// 完整文件路径；Client/OP 为 YAML，Workflow/Job 为 ZIP
    pub file: String,
}

#[derive(Args, Debug, Clone)]
pub struct EntityExportArgs {
    /// 名称、32 位 ID 或上一次 list 的序号
    pub id: String,
    /// 完整输出文件路径；父目录自动创建
    #[arg(long)]
    pub output: String,
    /// 覆盖已存在的文件
    #[arg(long)]
    pub force: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RunEntityArgs {
    /// 名称、32 位 ID 或上一次 list 的序号
    pub id: String,
    /// OP 执行必填：Client 名称、ID 或序号
    #[arg(long)]
    pub client: Option<String>,
    /// 入参 JSON 字符串；与 --inputs-file 互斥
    #[arg(long, conflicts_with = "inputs_file")]
    pub inputs: Option<String>,
    /// 入参 JSON 文件完整路径；与 --inputs 互斥
    #[arg(long = "inputs-file", conflicts_with = "inputs")]
    pub inputs_file: Option<String>,
    /// 工作区目录
    #[arg(long)]
    pub workspace: Option<String>,
    /// 投递后轮询到终态
    #[arg(long)]
    pub wait: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, Default)]
pub enum FormatArg {
    #[default]
    Json,
    Yaml,
}

impl From<FormatArg> for output::Format {
    fn from(f: FormatArg) -> Self {
        match f {
            FormatArg::Json => output::Format::Json,
            FormatArg::Yaml => output::Format::Yaml,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum ClientCmd {
    /// 列出 Client，并写入 client-list.json
    List(ListArgs),
    /// 查看单个 Client 详情
    Get(EntityGetArgs),
    /// 从 YAML 导入 Client
    Import(EntityImportArgs),
    /// 导出 Client 为 YAML
    Export(EntityExportArgs),
}

#[derive(Subcommand, Debug)]
pub enum OpCmd {
    /// 列出 OP，并写入 op-list.json
    List(ListArgs),
    /// 查看单个 OP 详情
    Get(EntityGetArgs),
    /// 执行 OP；必须指定 --client
    Run(RunEntityArgs),
    /// 从 YAML 导入 OP
    Import(EntityImportArgs),
    /// 导出 OP 为 YAML
    Export(EntityExportArgs),
}

#[derive(Subcommand, Debug)]
pub enum WorkflowCmd {
    /// 列出 Workflow，并写入 workflow-list.json
    List(ListArgs),
    /// 查看单个 Workflow 详情
    Get(EntityGetArgs),
    /// 执行 Workflow
    Run(RunEntityArgs),
    /// 从 ZIP 导入 Workflow
    Import(EntityImportArgs),
    /// 导出 Workflow 为 ZIP
    Export(EntityExportArgs),
}

#[derive(Subcommand, Debug)]
pub enum JobCmd {
    /// 列出 Job，并写入 job-list.json
    List(ListArgs),
    /// 查看单个 Job 详情
    Get(EntityGetArgs),
    /// 立即执行 Job
    Run(RunEntityArgs),
    /// 启用 Job
    Enable(IdArg),
    /// 停用 Job
    Disable(IdArg),
    /// 从 ZIP 导入 Job
    Import(EntityImportArgs),
    /// 导出 Job 为 ZIP
    Export(EntityExportArgs),
}

#[derive(Subcommand, Debug)]
pub enum RunsCmd {
    /// 列出运行历史，并写入 runs-list.json
    List(RunsListArgs),
    /// 查看 Run 或单个 Node 详情
    Get(RunsGetArgs),
    /// 整条重跑 Run
    Rerun(RunsRerunArgs),
    /// 终止 Run；普通终止需确认，--force 直接强制终止
    Terminate(RunsTerminateArgs),
    /// 导出运行历史为 XLSX
    Export(RunsExportArgs),
}

#[derive(Args, Debug, Clone, Default)]
pub struct RunsListArgs {
    /// 状态：waiting/running/terminating/success/failed/cancelled/timeout
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new([
        "waiting", "running", "terminating", "success", "failed", "cancelled", "timeout"
    ]))]
    pub status: Option<String>,
    /// 触发方式：manual/schedule/single_op/single_workflow/retry
    #[arg(long = "triggered-by", value_parser = clap::builder::PossibleValuesParser::new([
        "manual", "schedule", "single_op", "single_workflow", "retry"
    ]))]
    pub triggered_by: Option<String>,
    /// 目标类型：op/workflow
    #[arg(long = "target-kind", value_parser = clap::builder::PossibleValuesParser::new(["op", "workflow"]))]
    pub target_kind: Option<String>,
    /// Job 类型：persistent/virtual
    #[arg(long = "job-kind", value_parser = clap::builder::PossibleValuesParser::new(["persistent", "virtual"]))]
    pub job_kind: Option<String>,
    /// 时间范围：last_1h/last_24h/last_2d/last_3d/last_5d/last_30d
    #[arg(long = "time-range", value_parser = clap::builder::PossibleValuesParser::new([
        "last_1h", "last_24h", "last_2d", "last_3d", "last_5d", "last_30d"
    ]))]
    pub time_range: Option<String>,
    /// 工作区路径
    #[arg(long)]
    pub workspace: Option<String>,
    /// Job 版本号
    #[arg(long)]
    pub version: Option<String>,
    /// 在 Run 名称、目标名称中做包含筛选
    #[arg(long)]
    pub keyword: Option<String>,
    /// 页码，从 1 开始
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    pub page: u32,
    /// 每页条数，范围 1..=1000
    #[arg(long = "page-size", default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub page_size: u32,
    /// 输出全部匹配项，忽略分页
    #[arg(long)]
    pub all: bool,
    /// 以 JSON/YAML 输出列表，列表项带 index
    #[arg(long, value_enum)]
    pub format: Option<FormatArg>,
}

#[derive(Args, Debug, Clone)]
pub struct RunsGetArgs {
    /// runId 或上一次 runs list 的序号
    pub id: String,
    /// Node 的 stepId；提供时输出该 Node 的执行记录
    #[arg(long)]
    pub node: Option<String>,
    /// 输出格式
    #[arg(long, value_enum, default_value_t = FormatArg::Json)]
    pub format: FormatArg,
}

#[derive(Args, Debug, Clone)]
pub struct RunsRerunArgs {
    /// runId 或上一次 runs list 的序号
    pub id: String,
    /// 轮询新 Run 到终态
    #[arg(long)]
    pub wait: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RunsTerminateArgs {
    /// runId 或上一次 runs list 的序号
    pub id: String,
    /// 强制终止，不再确认
    #[arg(long)]
    pub force: bool,
    /// 跳过普通终止的 YES 确认
    #[arg(long)]
    pub yes: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RunsExportArgs {
    #[command(flatten)]
    pub filters: RunsListArgs,
    /// 完整 .xlsx 输出路径
    #[arg(long)]
    pub output: String,
    /// 覆盖已存在的文件
    #[arg(long)]
    pub force: bool,
}

pub fn run(global: GlobalArgs, command: Option<Command>) -> CliResult<()> {
    match command {
        Some(Command::InstallService(a)) => crate::service::install(&a),
        Some(Command::UninstallService(a)) => crate::service::uninstall(&a),
        Some(Command::Service(a)) => crate::service::run_dispatcher_foreground(a),
        Some(Command::Run) => Err(CliError::usage(
            "`run` 别名已移除：启动请用 `start`，执行 Job 请用 `job run`",
        )),
        _ => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| CliError::general(format!("创建 Tokio 运行时失败: {}", e)))?;
            rt.block_on(run_async(global, command))
        }
    }
}

async fn run_async(global: GlobalArgs, command: Option<Command>) -> CliResult<()> {
    let cmd = command.unwrap_or(Command::Start);
    match cmd {
        Command::Start => crate::daemon::run(global).await,
        Command::Status => {
            let api = http::ApiClient::new(base_url(&global, true)?)?;
            let v = api.get("/api/system/status").await?;
            output::print_value(&v, output::Format::Json)
        }
        Command::Version => {
            let api = http::ApiClient::new(base_url(&global, true)?)?;
            let v = api.get("/api/system/version").await?;
            output::print_value(&v, output::Format::Json)
        }
        Command::Client(cmd) => commands::entity::client(&global, cmd).await,
        Command::Op(cmd) => commands::entity::op(&global, cmd).await,
        Command::Workflow(cmd) => commands::entity::workflow(&global, cmd).await,
        Command::Job(cmd) => commands::entity::job(&global, cmd).await,
        Command::Runs(cmd) => commands::runs::dispatch(&global, cmd).await,
        _ => Err(CliError::usage("服务命令不在此路径执行")),
    }
}

pub fn base_url(global: &GlobalArgs, fallback: bool) -> CliResult<String> {
    if let Some(url) = global.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(url.trim_end_matches('/').to_string());
    }
    let run_dir = fsutil::resolve_run_dir(global.run_dir.as_deref());
    match instance::live_instance(&run_dir) {
        Ok(Some(info)) => Ok(info.base_url()),
        Ok(None) if fallback => Ok("http://127.0.0.1:7878".to_string()),
        Ok(None) => Err(CliError::no_daemon(format!(
            "未发现运行中的实例（运行目录 {}）；可先执行 ai-automation start，或用 --base-url 指定地址",
            run_dir.display()
        ))),
        Err(e) => Err(CliError::io(e)),
    }
}

pub fn run_dir(global: &GlobalArgs) -> PathBuf {
    fsutil::resolve_run_dir(global.run_dir.as_deref())
}

pub fn parse_inputs(input: Option<&str>) -> CliResult<Value> {
    match input {
        None => Ok(json!({})),
        Some(s) if s.trim().is_empty() => Ok(json!({})),
        Some(s) if s.starts_with('@') => {
            let path = &s[1..];
            let text = std::fs::read_to_string(path)
                .map_err(|e| CliError::io(format!("读取 inputs 文件 {} 失败: {}", path, e)))?;
            let v: Value = serde_json::from_str(&text)
                .map_err(|e| CliError::usage(format!("inputs 文件不是合法 JSON: {}", e)))?;
            if !v.is_object() {
                return Err(CliError::usage("inputs 必须是 JSON 对象"));
            }
            Ok(v)
        }
        Some(s) => {
            let v: Value = serde_json::from_str(s)
                .map_err(|e| CliError::usage(format!("--inputs 不是合法 JSON: {}", e)))?;
            if !v.is_object() {
                return Err(CliError::usage("--inputs 必须是 JSON 对象"));
            }
            Ok(v)
        }
    }
}

pub fn run_inputs(inputs: Option<&str>, inputs_file: Option<&str>) -> CliResult<Value> {
    if let Some(path) = inputs_file {
        let text = std::fs::read_to_string(path)
            .map_err(|e| CliError::io(format!("读取 inputs 文件 {} 失败: {}", path, e)))?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| CliError::usage(format!("--inputs-file 不是合法 JSON: {}", e)))?;
        if !v.is_object() {
            return Err(CliError::usage("--inputs-file 必须是 JSON 对象"));
        }
        return Ok(v);
    }
    parse_inputs(inputs)
}

pub fn filter_items(items: Vec<Value>, keyword: &Option<String>) -> Vec<Value> {
    match keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => items,
        Some(k) => {
            let k = k.to_lowercase();
            items
                .into_iter()
                .filter(|v| {
                    let name = v["name"].as_str().unwrap_or("").to_lowercase();
                    let desc = v["description"].as_str().unwrap_or("").to_lowercase();
                    name.contains(&k) || desc.contains(&k)
                })
                .collect()
        }
    }
}

pub fn page_items(items: Vec<Value>, page: u32, page_size: u32) -> Vec<Value> {
    let start = ((page.max(1) - 1) as usize) * page_size as usize;
    items.into_iter().skip(start).take(page_size as usize).collect()
}

#[cfg(test)]
#[path = "../tests/cli.rs"]
mod tests;
