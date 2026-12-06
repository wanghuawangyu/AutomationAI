// 执行历史接口：Job / Workflow / OP 三个维度，统一 {items,total,page,pageSize}
use super::utils::*;
use super::Resp;
use crate::engine::App;
use crate::repo;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::collections::HashMap;

fn page_args(q: &HashMap<String, String>) -> Result<(i64, i64), Resp> {
    let page = match q.get("page") {
        None => 1,
        Some(v) => match v.parse::<i64>() {
            Ok(n) if n >= 1 => n,
            _ => return Err(err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "page 必须为 ≥1 的整数")),
        },
    };
    let page_size = match q.get("pageSize") {
        None => 5,
        Some(v) => match v.parse::<i64>() {
            Ok(n) if (1..=100).contains(&n) => n,
            _ => return Err(err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "pageSize 必须为 1~100 的整数")),
        },
    };
    Ok((page, page_size))
}

fn page_json(items: Vec<Value>, total: i64, page: i64, page_size: i64) -> Value {
    json!({"items": items, "total": total, "page": page, "pageSize": page_size})
}

pub async fn job_runs(
    State(app): State<std::sync::Arc<App>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let (page, page_size) = match page_args(&q) { Ok(v) => v, Err(e) => return e };
    if db(&app, |c| repo::job_by_id(c, &id)).is_none() {
        return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在");
    }
    let (items, total) = db(&app, |c| repo::job_runs_page(c, &id, page, page_size));
    ok(page_json(items, total, page, page_size))
}

pub async fn workflow_runs(
    State(app): State<std::sync::Arc<App>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let (page, page_size) = match page_args(&q) { Ok(v) => v, Err(e) => return e };
    if db(&app, |c| repo::wf_by_id(c, &id)).is_none() {
        return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在");
    }
    let (items, total) = db(&app, |c| repo::workflow_runs_page(c, &id, page, page_size));
    ok(page_json(items, total, page, page_size))
}

pub async fn op_runs(
    State(app): State<std::sync::Arc<App>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let (page, page_size) = match page_args(&q) { Ok(v) => v, Err(e) => return e };
    if db(&app, |c| repo::op_by_id(c, &id)).is_none() {
        return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在");
    }
    let (items, total) = db(&app, |c| repo::op_runs_page(c, &id, page, page_size));
    ok(page_json(items, total, page, page_size))
}

#[cfg(test)]
#[path = "../tests/api/history.rs"]
mod tests;
