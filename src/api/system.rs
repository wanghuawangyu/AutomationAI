use super::utils::*;
use super::Resp;
use crate::repo;
use axum::extract::State;
use serde_json::json;

pub async fn system_status(State(app): State<std::sync::Arc<App>>) -> Resp {
    let active = db(&app, |c| repo::count_runs_status(c, &["running", "terminating"]));
    ok(json!({"status": "running", "uptimeMs": (now_ms() - app.started_at).to_string(), "activeRuns": active}))
}

pub async fn system_version() -> Resp { ok(json!({"version": "0.1.0"})) }

#[cfg(test)]
#[path = "../tests/api/system.rs"]
mod tests;
