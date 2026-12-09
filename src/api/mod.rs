// API 层入口：模块声明与路由表（列表统一 {items,total,page,pageSize}；错误统一 {"error":{code,message}}）
pub mod client;
pub mod history;
pub mod job;
pub mod op;
pub mod paging;
pub mod run;
pub mod settings_api;
pub mod static_file;
pub mod system;
pub mod utils;
pub mod workflow;

use crate::engine::App;
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;
use tower_http::trace::TraceLayer;

pub type Resp = (StatusCode, Json<Value>);

/// 路由表（含静态文件 fallback）
pub fn build_router(app: std::sync::Arc<App>) -> axum::Router {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/system/status", get(system::system_status))
        .route("/api/system/version", get(system::system_version))
        .route("/api/settings", get(settings_api::settings_get).put(settings_api::settings_put))
        .route("/api/settings/reset", post(settings_api::settings_reset))
        .route("/api/workspaces", get(settings_api::workspaces))
        // Client
        .route("/api/clients", get(client::clients_list).post(client::clients_create))
        .route("/api/clients/options", get(client::clients_options))
        .route("/api/clients/import", post(client::client_import))
        .route("/api/clients/:id", get(client::client_get).put(client::client_put).delete(client::client_delete))
        .route("/api/clients/:id/test", post(client::client_test))
        .route("/api/clients/:id/export", post(client::client_export))
        // OP
        .route("/api/ops", get(op::ops_list).post(op::ops_create))
        .route("/api/ops/options", get(op::ops_options))
        .route("/api/ops/import", post(op::op_import))
        .route("/api/ops/:id", get(op::op_get).put(op::op_put).delete(op::op_delete))
        .route("/api/ops/:id/execute", post(op::op_execute))
        .route("/api/ops/:id/export", post(op::op_export))
        // Workflow
        .route("/api/workflows", get(workflow::workflows_list).post(workflow::workflows_create))
        .route("/api/workflows/options", get(workflow::workflows_options))
        .route("/api/workflows/import", post(workflow::workflow_import))
        .route("/api/workflows/:id", get(workflow::workflow_get).put(workflow::workflow_put).delete(workflow::workflow_delete))
        .route("/api/workflows/:id/validate", post(workflow::workflow_validate))
        .route("/api/workflows/:id/execute", post(workflow::workflow_execute))
        .route("/api/workflows/:id/needs-update", get(workflow::workflow_needs_update))
        .route("/api/workflows/:id/outdated-nodes", get(workflow::workflow_outdated_nodes))
        .route("/api/workflows/:id/export", post(workflow::workflow_export))
        // Job
        .route("/api/jobs", get(job::jobs_list).post(job::jobs_create))
        .route("/api/jobs/options", get(job::jobs_options))
        .route("/api/jobs/import", post(job::job_import))
        .route("/api/jobs/:id", get(job::job_get).put(job::job_put).delete(job::job_delete))
        .route("/api/jobs/:id/run", post(job::job_run))
        .route("/api/jobs/:id/enable", post(job::job_enable))
        .route("/api/jobs/:id/disable", post(job::job_disable))
        .route("/api/jobs/:id/export", post(job::job_export))
        .route("/api/jobs/:id/last-run", get(job::job_last_run))
        .route("/api/jobs/:id/needs-update", get(job::job_needs_update))
        .route("/api/jobs/:id/runs", get(history::job_runs))
        // 执行历史（按对象）
        .route("/api/workflows/:id/runs", get(history::workflow_runs))
        .route("/api/ops/:id/runs", get(history::op_runs))
        // Runs
        .route("/api/runs", get(run::runs_list))
        .route("/api/runs/export", post(run::runs_export))
        .route("/api/runs/:id", get(run::run_get))
        .route("/api/runs/:id/status", get(run::run_status))
        .route("/api/runs/:id/steps", get(run::run_steps))
        .route("/api/runs/:id/steps/:step", get(run::run_step_records))
        .route("/api/runs/:id/steps/:step/output", get(run::run_step_output))
        .route("/api/runs/:id/terminate", post(run::run_terminate))
        .route("/api/runs/:id/rerun", post(run::run_rerun))
        .route("/api/runs/:id/retry", post(run::run_retry))
        .route("/api/runs/:id/can-retry", get(run::run_can_retry))
        .fallback(static_file::static_file)
        .with_state(app)
        .layer(TraceLayer::new_for_http())
}


#[cfg(test)]
#[path = "../tests/api/mod.rs"]
mod tests;
