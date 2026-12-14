-- AI 自动化 —— SQLite 建表脚本（对应 docs/202610/20261014-2008_设计CLI工作流编排器/schema.sql；差异：workflow_nodes.client_id 允许 NULL，
-- 以支持导入自足包在未绑定 Client 时的默认排布场景；其余结构一致）
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA user_version = 1;

CREATE TABLE IF NOT EXISTS clients (
    client_id       TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    description     TEXT,
    type            TEXT NOT NULL CHECK (type IN ('prompt','bash','python','powershell')),
    command         TEXT,
    args_template   TEXT,
    input_mode      TEXT CHECK (input_mode IN ('arg','stdin','file')),
    output_mode     TEXT CHECK (output_mode IN ('text','json','jsonl')),
    output_json_path TEXT,
    exit_code_success TEXT,
    binary_path     TEXT,
    -- 该 Client 执行时注入的环境变量：JSON 数组文本，元素 {"name":"K","value":"V"}；空数组 '[]' 表示不配置
    client_env      TEXT NOT NULL DEFAULT '[]',
    created_at_ms   TEXT NOT NULL,
    updated_at_ms   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_clients_type ON clients(type);
CREATE INDEX IF NOT EXISTS idx_clients_created ON clients(created_at_ms DESC, client_id DESC);

CREATE TABLE IF NOT EXISTS ops (
    op_id           TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    type            TEXT NOT NULL CHECK (type IN ('prompt','bash','python','powershell')),
    description     TEXT,
    content         TEXT NOT NULL,
    workspace       TEXT NOT NULL DEFAULT '',
    timeout_seconds  INTEGER NOT NULL DEFAULT 60,
    interactive     INTEGER NOT NULL DEFAULT 0,
    version         INTEGER NOT NULL DEFAULT 1,
    inputs          TEXT NOT NULL DEFAULT '[]',
    outputs         TEXT NOT NULL DEFAULT '[]',
    created_at_ms   TEXT NOT NULL,
    updated_at_ms   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ops_type ON ops(type);
CREATE INDEX IF NOT EXISTS idx_ops_name ON ops(name);
CREATE INDEX IF NOT EXISTS idx_ops_created ON ops(created_at_ms DESC, op_id DESC);

CREATE TABLE IF NOT EXISTS workflows (
    workflow_id     TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    description     TEXT,
    workspace       TEXT NOT NULL DEFAULT '',
    version         INTEGER NOT NULL DEFAULT 1,
    inputs          TEXT NOT NULL DEFAULT '[]',
    outputs         TEXT NOT NULL DEFAULT '[]',
    edges           TEXT NOT NULL DEFAULT '[]',
    created_at_ms   TEXT NOT NULL,
    updated_at_ms   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_workflows_name ON workflows(name);
CREATE INDEX IF NOT EXISTS idx_workflows_created ON workflows(created_at_ms DESC, workflow_id DESC);

CREATE TABLE IF NOT EXISTS workflow_nodes (
    workflow_node_id TEXT PRIMARY KEY,
    label           TEXT NOT NULL,
    workflow_id     TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('start','op','end')),
    op_id           TEXT,
    op_version      INTEGER,
    client_id       TEXT,
    bindings        TEXT,
    retry           TEXT,
    position_x      REAL,
    position_y      REAL,
    FOREIGN KEY (workflow_id) REFERENCES workflows(workflow_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_wf_nodes_wf ON workflow_nodes(workflow_id);

CREATE TABLE IF NOT EXISTS jobs (
    job_id          TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    description     TEXT,
    kind            TEXT NOT NULL DEFAULT 'persistent' CHECK (kind = 'persistent'),
    version         INTEGER NOT NULL DEFAULT 1,
    target          TEXT NOT NULL,
    workspace       TEXT NOT NULL,
    inputs          TEXT NOT NULL DEFAULT '{}',
    trigger         TEXT NOT NULL,
    concurrency     TEXT NOT NULL DEFAULT 'skip' CHECK (concurrency IN ('skip','queue','parallel')),
    enabled         INTEGER NOT NULL DEFAULT 1,
    created_at_ms   TEXT NOT NULL,
    updated_at_ms   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_jobs_enabled ON jobs(enabled);
CREATE INDEX IF NOT EXISTS idx_jobs_name ON jobs(name);
CREATE INDEX IF NOT EXISTS idx_jobs_created ON jobs(created_at_ms DESC, job_id DESC);

CREATE TABLE IF NOT EXISTS job_runs (
    run_id          TEXT PRIMARY KEY,
    job_id          TEXT NOT NULL,
    job_kind        TEXT NOT NULL CHECK (job_kind IN ('persistent','virtual')),
    job_version     INTEGER,
    job_name        TEXT,
    triggered_by    TEXT NOT NULL CHECK (triggered_by IN ('manual','schedule','single_op','single_workflow','retry')),
    target_kind     TEXT NOT NULL CHECK (target_kind IN ('op','workflow')),
    target_id       TEXT NOT NULL,
    target_version  INTEGER NOT NULL,
    target_name     TEXT NOT NULL,
    name            TEXT NOT NULL,
    inputs          TEXT NOT NULL DEFAULT '{}',
    workspace       TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'waiting'
                    CHECK (status IN ('waiting','running','terminating','success','failed','cancelled','timeout')),
    terminated_by    TEXT CHECK (terminated_by IN ('timeout','cancelled','error')),
    timeout_step_id TEXT,
    timeout_op_name TEXT,
    retry_from_run_id  TEXT,
    retry_from_step_id TEXT,
    retry_from_step_ids TEXT NOT NULL DEFAULT '[]',
    cancel_mode     TEXT CHECK (cancel_mode IN ('graceful','force')),
    started_at_ms   TEXT,
    finished_at_ms  TEXT,
    duration_ms     INTEGER,
    created_at_ms   TEXT NOT NULL,
    updated_at_ms   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_runs_status ON job_runs(status);
CREATE INDEX IF NOT EXISTS idx_runs_job ON job_runs(job_id);
CREATE INDEX IF NOT EXISTS idx_runs_started ON job_runs(started_at_ms);
CREATE INDEX IF NOT EXISTS idx_runs_target ON job_runs(target_kind, target_id, started_at_ms);
CREATE INDEX IF NOT EXISTS idx_runs_job_started ON job_runs(job_id, started_at_ms);
CREATE INDEX IF NOT EXISTS idx_runs_triggered ON job_runs(triggered_by);
CREATE INDEX IF NOT EXISTS idx_runs_updated ON job_runs(updated_at_ms);
CREATE INDEX IF NOT EXISTS idx_runs_job_created ON job_runs(job_id, CAST(created_at_ms AS INTEGER) DESC, run_id DESC);
CREATE INDEX IF NOT EXISTS idx_runs_created ON job_runs(CAST(created_at_ms AS INTEGER) DESC, run_id DESC);
CREATE INDEX IF NOT EXISTS idx_runs_list_order ON job_runs(
  COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) DESC,
  CAST(created_at_ms AS INTEGER) DESC,
  run_id DESC
);

CREATE TABLE IF NOT EXISTS step_records (
    record_id       TEXT PRIMARY KEY,
    run_id          TEXT NOT NULL,
    step_id         TEXT NOT NULL,
    activation_seq  INTEGER NOT NULL DEFAULT 1,
    retry_seq       INTEGER NOT NULL DEFAULT 1,
    op_id           TEXT NOT NULL,
    op_version      INTEGER NOT NULL,
    op_name         TEXT NOT NULL,
    client_id       TEXT,
    -- Client 名称快照：执行当时该 Client 的 name，供运行历史展示（Client 改名/删除后仍显示原名）
    client_name     TEXT,
    source          TEXT NOT NULL DEFAULT 'job' CHECK (source IN ('job','step')),
    status          TEXT NOT NULL DEFAULT 'waiting'
                    CHECK (status IN ('waiting','running','success','failed','timeout','cancelled')),
    inputs          TEXT NOT NULL DEFAULT '{}',
    body_snapshot   TEXT,
    workspace       TEXT,
    outputs         TEXT,
    raw_output      TEXT,
    exit_code       INTEGER,
    error           TEXT,
    timeout_ms      INTEGER,
    timed_out       INTEGER NOT NULL DEFAULT 0,
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    not_before_ms   TEXT,
    created_at_ms   TEXT NOT NULL,
    started_at_ms   TEXT,
    finished_at_ms  TEXT,
    duration_ms     INTEGER,
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_steps_run ON step_records(run_id);
CREATE INDEX IF NOT EXISTS idx_steps_op ON step_records(op_id);
CREATE INDEX IF NOT EXISTS idx_steps_status ON step_records(status);
CREATE INDEX IF NOT EXISTS idx_steps_run_status ON step_records(run_id, status);
CREATE INDEX IF NOT EXISTS idx_steps_waiting ON step_records(status, created_at_ms) WHERE status = 'waiting';
CREATE UNIQUE INDEX IF NOT EXISTS uq_steps_execution ON step_records(run_id, step_id, activation_seq, retry_seq);

-- 重试锚点：一个 Run 内导致 Workflow 无法继续的节点集合。合成锚点没有 step_records 记录。
CREATE TABLE IF NOT EXISTS run_retry_anchors (
    run_id          TEXT NOT NULL,
    step_id         TEXT NOT NULL,
    op_id           TEXT NOT NULL,
    op_version      INTEGER NOT NULL DEFAULT 1,
    op_name         TEXT NOT NULL,
    status          TEXT NOT NULL
                    CHECK (status IN ('success','failed','timeout','cancelled')),
    reason          TEXT NOT NULL
                    CHECK (reason IN (
                        'failed_no_outgoing',
                        'timeout_no_outgoing',
                        'cancelled_running',
                        'cancelled_successor',
                        'success_no_outgoing'
                    )),
    synthetic       INTEGER NOT NULL DEFAULT 0,
    activation_seq  INTEGER,
    retry_seq       INTEGER,
    sort_order      INTEGER NOT NULL DEFAULT 0,
    created_at_ms   TEXT NOT NULL,
    PRIMARY KEY (run_id, step_id),
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_retry_anchors_run ON run_retry_anchors(run_id, sort_order);

CREATE TABLE IF NOT EXISTS engine_events (
    event_id      TEXT PRIMARY KEY,
    run_id        TEXT NOT NULL,
    event_type      TEXT NOT NULL CHECK (event_type IN
                    ('engine_start','dispatch_step','step_completed','apply_retry','walk_edge','workflow_done','terminate')),
    step_id         TEXT,
    step_status     TEXT CHECK (step_status IN ('success','failed','timeout')),
    payload         TEXT,
    processed       INTEGER NOT NULL DEFAULT 0,
    created_at_ms   TEXT NOT NULL,
    processed_at_ms TEXT,
    soft_deleted_at_ms TEXT,
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_evts_run       ON engine_events(run_id);
CREATE INDEX IF NOT EXISTS idx_evts_processed ON engine_events(processed);
CREATE INDEX IF NOT EXISTS idx_evts_created   ON engine_events(created_at_ms);

CREATE TABLE IF NOT EXISTS run_edge_state (
    run_id        TEXT NOT NULL,
    edge_key      TEXT NOT NULL,
    from_workflow_node_id  TEXT NOT NULL,
    state         TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','activated','dropped')),
    updated_at_ms TEXT NOT NULL,
    PRIMARY KEY (run_id, edge_key),
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_run_edge_state_run  ON run_edge_state(run_id);
CREATE INDEX IF NOT EXISTS idx_run_edge_state_from ON run_edge_state(run_id, from_workflow_node_id);

CREATE TABLE IF NOT EXISTS run_node_state (
    run_id            TEXT NOT NULL,
    workflow_node_id           TEXT NOT NULL,
    activation_seq    INTEGER NOT NULL DEFAULT 1,
    pending_in_edges  INTEGER NOT NULL,
    activated_in_edges INTEGER NOT NULL DEFAULT 0,
    -- status: pending=待激活 / running=执行中 / done=已完成 / skipped=显式跳过（条件不满足等待） / dropped=被丢弃
    -- dropped：全部入边均为 dropped 时节点不参与执行，与 skipped（节点自身被判跳过）区分
    status            TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','running','done','skipped','dropped')),
    updated_at_ms     TEXT NOT NULL,
    PRIMARY KEY (run_id, workflow_node_id),
    FOREIGN KEY (run_id) REFERENCES job_runs(run_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_run_node_state_run ON run_node_state(run_id);
