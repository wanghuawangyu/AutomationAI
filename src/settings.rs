// 配置管理（crud-06）：ai-automation.json 唯一事实来源；只读项/派生项不落盘；原子写回
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const READONLY_KEYS: &[&str] = &[
    "db_path", "workspace_root", "config_version", "db_version", "worker_pool_size", "worker_max_concurrency",
];

pub const LIMITS: &[(&str, i64)] = &[
    ("general.poll_interval_ms", 60000),
    ("client.client_import_max_bytes", 104857600),
    ("op.op_import_max_bytes", 104857600),
    ("workflow.workflow_max_nodes", 1000),
    ("history.job_queue_waiting_max", 1000),
    ("history.job_queue_running_max", 10),
    ("history.history_max_per_job", 1000),
    ("history.history_max_total", 100000),
    ("history.history_max_age_days", 180),
    ("engine.max_loop_multiplier", 10000),
    ("engine.engine_event_retention_days", 30),
    ("runner.runner_poll_interval_ms", 60000),
    ("runner.runner_batch_size", 100),
    ("scheduler.scheduler_max_jobs", 1000),
    ("log.log_max_files", 100),
];

const BOOL_KEYS: &[&str] = &["workflow.workflow_auto_layout"];
const ENUM_KEYS: &[(&str, &[&str])] = &[("log.log_level", &["debug", "info", "warn", "error"])];

pub fn defaults_json(run_dir: &Path, db_version: i64) -> Value {
    let rd = run_dir.to_string_lossy().replace('/', "\\");
    json!({
        "runDir": rd,
        "general": {
            "poll_interval_ms": "2000",
            "db_path": format!("{}\\data\\data.db", rd),
            "workspace_root": format!("{}\\workspaces", rd),
            "config_version": "1",
            "db_version": db_version.to_string()
        },
        "client": { "client_import_max_bytes": "1048576" },
        "op": { "op_import_max_bytes": "1048576" },
        "workflow": { "workflow_max_nodes": "200", "workflow_auto_layout": "true" },
        "history": {
            "job_queue_waiting_max": "20",
            "job_queue_running_max": "10",
            "history_max_per_job": "10",
            "history_max_total": "1000",
            "history_max_age_days": "180"
        },
        "engine": { "max_loop_multiplier": "0", "engine_event_retention_days": "1" },
        "worker": { "worker_pool_size": "15", "worker_max_concurrency": "15" },
        "runner": { "runner_poll_interval_ms": "1000", "runner_batch_size": "10" },
        "scheduler": { "scheduler_max_jobs": "100" },
        "log": { "log_level": "info", "log_max_files": "10" }
    })
}

pub struct Settings {
    pub value: Value,             // 全量配置（含只读/派生，内存态）
    pub path: PathBuf,            // ai-automation.json 路径
    pub run_dir: PathBuf,
    pub db_version: i64,
}

impl Settings {
    pub fn load(run_dir: &Path, db_version: i64) -> Settings {
        let path = run_dir.join("ai-automation.json");
        let mut s = Settings { value: defaults_json(run_dir, db_version), path: path.clone(), run_dir: run_dir.to_path_buf(), db_version };
        if path.exists() {
            match std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                Some(v) => {
                    // 已有配置按分组覆盖（缺项用默认补齐；config_version 缺失视为 v1）
                    if let (Some(dst), Some(src)) = (s.value.as_object_mut(), v.as_object()) {
                        for (g, gv) in src {
                            if g == "runDir" { continue; }
                            if let (Some(dg), Some(sgv)) = (dst.get_mut(g).and_then(|x| x.as_object_mut()), gv.as_object()) {
                                for (k, kv) in sgv { dg.insert(k.clone(), kv.clone()); }
                            }
                        }
                    }
                }
                None => { /* 损坏 → 按默认（备份原文件） */ let _ = std::fs::copy(&path, run_dir.join("ai-automation.json.bak")); }
            }
        } else {
            let _ = s.write_back();
        }
        // 只读项强制按 runDir 重推导（不信任盘上旧值）；config_version 保留盘上值（缺省 1）
        if let Some(g) = s.value.get_mut("general").and_then(|x| x.as_object_mut()) {
            let rd = run_dir.to_string_lossy().replace('/', "\\");
            g.insert("db_path".into(), json!(format!("{}\\data\\data.db", rd)));
            g.insert("workspace_root".into(), json!(format!("{}\\workspaces", rd)));
            g.entry("config_version".to_string()).or_insert(json!("1"));
            g.insert("db_version".into(), json!(db_version.to_string()));
        }
        s.derive_worker();
        s
    }

    pub fn derive_worker(&mut self) {
        let run_max: i64 = self.get_num("history.job_queue_running_max").unwrap_or(10);
        let pool = (run_max as f64 * 1.5).ceil() as i64;
        self.set_only("worker.worker_pool_size", pool.to_string());
        self.set_only("worker.worker_max_concurrency", pool.to_string());
    }

    pub fn get_str(&self, dotted: &str) -> Option<String> {
        let mut cur = &self.value;
        for part in dotted.split('.') {
            cur = cur.get(part)?;
        }
        cur.as_str().map(|s| s.to_string())
    }

    pub fn get_num(&self, dotted: &str) -> Option<i64> {
        self.get_str(dotted).and_then(|s| s.parse::<i64>().ok())
    }

    pub fn get_bool(&self, dotted: &str) -> bool {
        self.get_str(dotted).map(|s| s == "true").unwrap_or(false)
    }

    fn set_only(&mut self, dotted: &str, val: String) {
        let mut cur = &mut self.value;
        let parts: Vec<&str> = dotted.split('.').collect();
        for part in &parts[..parts.len() - 1] {
            cur = cur.get_mut(*part).unwrap();
        }
        if let Some(obj) = cur.as_object_mut() {
            obj.insert(parts[parts.len() - 1].to_string(), Value::String(val));
        }
    }

    /// PUT：先校验后写入（crud-06 3.4）；只读项/未知 key/枚举/布尔/上限命中 → Err(message)
    pub fn update(&mut self, body: &Value) -> Result<(), String> {
        let mut errs: Vec<String> = Vec::new();
        let obj = match body.as_object() { Some(o) => o, None => return Err("请求体非法".into()) };
        for (g, gv) in obj {
            if self.value.get(g).and_then(|x| x.as_object()).is_none() {
                errs.push(format!("未知配置分组: {}", g));
                continue;
            }
            if let Some(items) = gv.as_object() {
                for (k, kv) in items {
                    let gk = format!("{}.{}", g, k);
                    let val = match kv { Value::String(s) => s.clone(), other => other.to_string() };
                    if READONLY_KEYS.contains(&k.as_str()) { errs.push(format!("只读配置不可修改: {}", gk)); continue; }
                    if self.get_str(&gk).is_none() { errs.push(format!("未知配置项: {}", gk)); continue; }
                    if let Some((_, allowed)) = ENUM_KEYS.iter().find(|(key, _)| key == &gk) {
                        if !allowed.contains(&val.as_str()) { errs.push(format!("{} 取值非法: {}", gk, val)); continue; }
                    }
                    if BOOL_KEYS.contains(&gk.as_str()) && val != "true" && val != "false" {
                        errs.push(format!("{} 须为 true/false", gk)); continue;
                    }
                    if let Some((_, max)) = LIMITS.iter().find(|(key, _)| key == &gk) {
                        match val.parse::<i64>() {
                            Ok(v) => {
                                if v < 0 { errs.push(format!("{}={}（不能为负数）", gk, v)); continue; }
                                let exempt = gk == "engine.max_loop_multiplier" && v == 0;
                                if !exempt && v > *max { errs.push(format!("{}={}（上限 {}）", gk, v, max)); }
                            }
                            Err(_) => errs.push(format!("{} 须为整数: {}", gk, val)),
                        }
                    }
                }
            }
        }
        if !errs.is_empty() { return Err(errs.join("；")); }
        for (g, gv) in obj {
            if let Some(items) = gv.as_object() {
                for (k, kv) in items {
                    if READONLY_KEYS.contains(&k.as_str()) { continue; }
                    let val = match kv { Value::String(s) => s.clone(), other => match other { Value::Bool(b) => b.to_string(), _ => other.to_string() } };
                    self.set_only(&format!("{}.{}", g, k), val);
                }
            }
        }
        self.derive_worker();
        self.write_back().map_err(|e| format!("配置写回失败: {}", e))?;
        Ok(())
    }

    /// reset（crud-06 3.5）：可配置项回默认；只读项/派生项不参与
    pub fn reset(&mut self) -> Result<(), String> {
        let def = defaults_json(&self.run_dir, self.db_version);
        if let (Some(cur), Some(d)) = (self.value.as_object_mut(), def.as_object()) {
            for (g, gv) in d {
                if g == "runDir" { continue; }
                if let (Some(cg), Some(dgv)) = (cur.get_mut(g).and_then(|x| x.as_object_mut()), gv.as_object()) {
                    for (k, kv) in dgv {
                        if READONLY_KEYS.contains(&k.as_str()) { continue; }
                        cg.insert(k.clone(), kv.clone());
                    }
                }
            }
        }
        self.derive_worker();
        self.write_back().map_err(|e| format!("配置写回失败: {}", e))
    }

    pub fn write_back(&self) -> std::io::Result<()> {
        // 落盘剥离只读/派生项（crud-06 3.4 第 7 步）：db_path / workspace_root / db_version / worker_*；
        // config_version 由配置模块维护、存于 JSON（保留）。
        let mut disk = self.value.clone();
        if let Some(obj) = disk.as_object_mut() {
            for g in ["general", "worker"] {
                if let Some(gm) = obj.get_mut(g).and_then(|x| x.as_object_mut()) {
                    for k in ["db_path", "workspace_root", "db_version", "worker_pool_size", "worker_max_concurrency"] {
                        gm.remove(k);
                    }
                }
            }
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&disk).unwrap_or_default())?;
        std::fs::rename(&tmp, &self.path)
    }

    // 业务读取快捷
    pub fn waiting_max(&self) -> i64 { self.get_num("history.job_queue_waiting_max").unwrap_or(20) }
    pub fn running_max(&self) -> i64 { self.get_num("history.job_queue_running_max").unwrap_or(10) }
    pub fn loop_multiplier(&self) -> i64 { self.get_num("engine.max_loop_multiplier").unwrap_or(0) }
    pub fn op_import_max(&self) -> i64 { self.get_num("op.op_import_max_bytes").unwrap_or(1048576) }
    pub fn client_import_max(&self) -> i64 { self.get_num("client.client_import_max_bytes").unwrap_or(1048576) }
    pub fn scheduler_max_jobs(&self) -> i64 { self.get_num("scheduler.scheduler_max_jobs").unwrap_or(100) }
    pub fn workflow_max_nodes(&self) -> i64 { self.get_num("workflow.workflow_max_nodes").unwrap_or(200) }
    pub fn workflow_auto_layout(&self) -> bool { self.get_bool("workflow.workflow_auto_layout") }
    pub fn history_max_per_job(&self) -> i64 { self.get_num("history.history_max_per_job").unwrap_or(10) }
    pub fn history_max_total(&self) -> i64 { self.get_num("history.history_max_total").unwrap_or(1000) }
    pub fn history_max_age_days(&self) -> i64 { self.get_num("history.history_max_age_days").unwrap_or(180) }
    pub fn engine_event_retention_days(&self) -> i64 { self.get_num("engine.engine_event_retention_days").unwrap_or(1) }
    pub fn runner_poll_interval_ms(&self) -> u64 { self.get_num("runner.runner_poll_interval_ms").unwrap_or(1000).max(50) as u64 }
    pub fn runner_batch_size(&self) -> usize { self.get_num("runner.runner_batch_size").unwrap_or(10).max(1) as usize }
    pub fn log_level(&self) -> log::LevelFilter {
        match self.get_str("log.log_level").unwrap_or_else(|| "info".into()).as_str() {
            "debug" => log::LevelFilter::Debug,
            "warn" => log::LevelFilter::Warn,
            "error" => log::LevelFilter::Error,
            _ => log::LevelFilter::Info,
        }
    }
    pub fn log_max_files(&self) -> usize { self.get_num("log.log_max_files").unwrap_or(10).max(1) as usize }
    pub fn worker_pool_size(&self) -> usize { self.get_num("worker.worker_pool_size").unwrap_or(15).max(1) as usize }
    pub fn worker_max_concurrency(&self) -> usize { self.get_num("worker.worker_max_concurrency").unwrap_or(15).max(1) as usize }
}

/// JSON 输出（GET /api/settings：全部为 string 值；另附 __meta 只读/上限/枚举元数据供前端复用，不含配置值）
pub fn settings_json(s: &Settings) -> Value {
    let mut out = Map::new();
    out.insert("runDir".into(), Value::String(s.run_dir.to_string_lossy().replace('/', "\\")));
    if let Some(obj) = s.value.as_object() {
        for (g, gv) in obj {
            if g == "runDir" { continue; }
            if let Some(items) = gv.as_object() {
                let mut m = Map::new();
                for (k, kv) in items {
                    let v = match kv { Value::String(x) => x.clone(), other => other.to_string() };
                    m.insert(k.clone(), Value::String(v));
                }
                out.insert(g.clone(), Value::Object(m));
            }
        }
    }
    // __meta：配置项元数据（唯一来源 = 本模块三张表），前端不硬编码上限/只读/枚举清单
    let limits: Map<String, Value> = LIMITS
        .iter()
        .map(|(k, v)| (k.to_string(), Value::from(*v)))
        .collect();
    let enums: Map<String, Value> = ENUM_KEYS
        .iter()
        .map(|(k, opts)| (k.to_string(), Value::from(opts.to_vec())))
        .collect();
    out.insert(
        "__meta".into(),
        json!({
            "readonly": READONLY_KEYS,
            "limits": limits,
            "enums": enums
        }),
    );
    Value::Object(out)
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;
