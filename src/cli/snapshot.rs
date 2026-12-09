// 列表快照与序号解析：每个资源一个文件、一把 OS 锁。
use super::error::{CliError, CliResult};
use crate::fsutil::write_atomic;
use crate::lock::{FileLock, LockError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Client,
    Op,
    Workflow,
    Job,
    Runs,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Client => "client",
            Kind::Op => "op",
            Kind::Workflow => "workflow",
            Kind::Job => "job",
            Kind::Runs => "runs",
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Kind::Client => "client-list.json",
            Kind::Op => "op-list.json",
            Kind::Workflow => "workflow-list.json",
            Kind::Job => "job-list.json",
            Kind::Runs => "runs-list.json",
        }
    }

    pub fn lock_name(self) -> &'static str {
        match self {
            Kind::Client => "client-list.lock",
            Kind::Op => "op-list.lock",
            Kind::Workflow => "workflow-list.lock",
            Kind::Job => "job-list.lock",
            Kind::Runs => "runs-list.lock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub schema_version: u32,
    pub kind: String,
    pub base_url: String,
    pub created_at_ms: i64,
    pub filters: Value,
    pub total: i64,
    pub items: Vec<SnapshotItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotItem {
    pub index: u32,
    pub id: String,
    pub name: String,
    pub summary: Value,
}

pub fn snapshot_dir(run_dir: &Path) -> PathBuf {
    run_dir.join(".cli-temp")
}

pub fn snapshot_path(run_dir: &Path, kind: Kind) -> PathBuf {
    snapshot_dir(run_dir).join(kind.file_name())
}

fn lock_path(run_dir: &Path, kind: Kind) -> PathBuf {
    snapshot_dir(run_dir).join(kind.lock_name())
}

pub fn acquire(run_dir: &Path, kind: Kind) -> CliResult<FileLock> {
    std::fs::create_dir_all(snapshot_dir(run_dir))
        .map_err(|e| CliError::io(format!("创建快照目录失败: {}", e)))?;
    FileLock::acquire(&lock_path(run_dir, kind), Duration::from_secs(5)).map_err(|e| match e {
        LockError::Timeout => CliError::conflict(format!("等待 {} 列表锁超时（5 秒）", kind.as_str())),
        LockError::Io(e) => CliError::io(format!("获取 {} 列表锁失败: {}", kind.as_str(), e)),
    })
}

pub fn with_lock<T>(run_dir: &Path, kind: Kind, f: impl FnOnce() -> CliResult<T>) -> CliResult<T> {
    let lock = acquire(run_dir, kind)?;
    let result = f();
    drop(lock);
    result
}

fn pick(item: &Value, keys: &[&str]) -> Value {
    let mut m = serde_json::Map::new();
    for k in keys {
        m.insert((*k).to_string(), item.get(*k).cloned().unwrap_or(Value::Null));
    }
    Value::Object(m)
}

fn summary_for(kind: Kind, item: &Value) -> Value {
    match kind {
        Kind::Client => pick(item, &["type", "description"]),
        Kind::Op => pick(item, &["version", "type", "description"]),
        Kind::Workflow => pick(item, &["version", "nodeCount", "needsUpdate", "description"]),
        Kind::Job => {
            let mut m = match pick(
                item,
                &[
                    "version",
                    "kind",
                    "enabled",
                    "targetKind",
                    "targetName",
                    "needsUpdate",
                    "description",
                ],
            ) {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            if m.get("targetKind").map(|v| v.is_null()).unwrap_or(true) {
                if let Some(k) = item["target"]["kind"].as_str() {
                    m.insert("targetKind".into(), json!(k));
                }
            }
            Value::Object(m)
        }
        Kind::Runs => {
            let mut m = match pick(
                item,
                &[
                    "targetKind",
                    "targetName",
                    "status",
                    "triggeredBy",
                    "startedAtMs",
                    "durationMs",
                    "jobKind",
                ],
            ) {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            for (dst, src) in [("targetKind", "/target/kind"), ("targetName", "/target/name")] {
                if m.get(dst).map(|v| v.is_null()).unwrap_or(true) {
                    if let Some(v) = item.pointer(src) {
                        m.insert(dst.into(), v.clone());
                    }
                }
            }
            Value::Object(m)
        }
    }
}

pub fn save(
    run_dir: &Path,
    kind: Kind,
    base_url: &str,
    filters: Value,
    items: &[Value],
    id_key: &str,
    name_key: &str,
) -> CliResult<Snapshot> {
    let mut snap_items = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        snap_items.push(SnapshotItem {
            index: (i + 1) as u32,
            id: item[id_key].as_str().unwrap_or("").to_string(),
            name: item[name_key].as_str().unwrap_or("").to_string(),
            summary: summary_for(kind, item),
        });
    }
    let snap = Snapshot {
        schema_version: 1,
        kind: kind.as_str().to_string(),
        base_url: base_url.to_string(),
        created_at_ms: crate::util::now_ms(),
        filters,
        total: items.len() as i64,
        items: snap_items,
    };
    let bytes = serde_json::to_vec_pretty(&snap).map_err(|e| CliError::general(e.to_string()))?;
    write_atomic(&snapshot_path(run_dir, kind), &bytes)?;
    Ok(snap)
}

pub fn load(run_dir: &Path, kind: Kind, base_url: &str) -> CliResult<Snapshot> {
    let path = snapshot_path(run_dir, kind);
    let bytes = std::fs::read(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CliError::snapshot_missing(format!(
                "未找到 {} 列表快照，请先执行 `ai-automation {} list`",
                kind.as_str(),
                kind.as_str()
            ))
        } else {
            CliError::io(format!("读取快照失败: {}", e))
        }
    })?;
    let snap: Snapshot = serde_json::from_slice(&bytes)
        .map_err(|e| CliError::snapshot_corrupt(format!("快照损坏，请重新执行 list: {}", e)))?;
    if snap.schema_version != 1 {
        return Err(CliError::snapshot_corrupt(format!(
            "快照版本 {} 不受支持，请重新执行 list",
            snap.schema_version
        )));
    }
    if snap.kind != kind.as_str()
        || snap.total != snap.items.len() as i64
        || snap.items.iter().enumerate().any(|(i, item)| item.index as usize != i + 1)
    {
        return Err(CliError::snapshot_corrupt("快照结构不匹配，请重新执行 list"));
    }
    if snap.base_url.trim_end_matches('/') != base_url.trim_end_matches('/') {
        return Err(CliError::new(
            8,
            "BASE_URL_MISMATCH",
            format!(
                "快照属于 {}，当前连接为 {}；请重新执行 list",
                snap.base_url, base_url
            ),
        ));
    }
    Ok(snap)
}

pub fn resolve_index(run_dir: &Path, kind: Kind, base_url: &str, index: u64) -> CliResult<SnapshotItem> {
    let lock = acquire(run_dir, kind)?;
    let snap = load(run_dir, kind, base_url)?;
    drop(lock);
    snap.items
        .into_iter()
        .find(|i| i.index as u64 == index)
        .ok_or_else(|| CliError::new(7, "NOT_FOUND", format!("序号 {} 超出 {} 列表范围（共 {} 项）", index, kind.as_str(), snap.total)))
}

pub fn is_index(s: &str) -> Option<u64> {
    if s.len() < 32 && !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        s.parse::<u64>().ok()
    } else {
        None
    }
}

pub fn is_id(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
}
