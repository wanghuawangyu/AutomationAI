/**
 * api.js —— 前端数据访问层（真实后端 HTTP 版）
 * 全局面（页面零改动或最小改动）：
 *   - 列表数据缓存在 CLIENTS / OPS / WORKFLOWS / JOBS / RUNS（原地清空+填充，保持引用稳定）
 *   - SETTINGS（经 GET /api/settings 填充）
 *   - mockFetch(path, options) → fetch；响应顺带刷新对应缓存
 *   - 纯函数：listItems / errorCode / errorText / triggerTextOf / escText / escJsStr / fmtTime /
 *     slugName / targetNameOf / lastRunOfJob / lastRunSummaryOf / needsUpdateOfJob / outdatedNodesOf /
 *     failedStepOf / stepRecordsOf / lastRecordOf / runResultOf / canRerunOf / canRetryOf /
 *     validateWorkflowOf / clientsForOpType / SETTING_LIMITS / READONLY_SETTING_KEYS / __uid32
 */

/** 列表响应 → 数组：兼容 `{items,total,page,pageSize}` 包裹结构 */
function listItems(res) {
  return (res && res.items) || res || [];
}

/* ---------- 错误响应统一口径：{"error":{code,message}} ---------- */
function __err(code, message) {
  return { error: { code: code, message: message } };
}
function errorCode(res) {
  return (res && res.error && res.error.code) || '';
}
function errorText(res) {
  if (!res || !res.error) return '';
  if (typeof res.error === 'string') return res.error;
  return res.error.message || res.error.code || '';
}

/* ---------- triggeredBy 展示映射（5 值全量） ---------- */
var TRIGGER_TEXT = {
  manual: '持久 Job / 手动',
  schedule: '持久 Job / 定时',
  single_op: '单次执行 · OP',
  single_workflow: '单次执行 · Workflow',
  retry: '持久 Job / 重试'
};
function triggerTextOf(triggeredBy) {
  return TRIGGER_TEXT[triggeredBy] || triggeredBy || '';
}

/* ---------- 输出转义（R6-S1） ---------- */
function escText(s) {
  return String(s == null ? '' : s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}
/* 多行文本展示前统一换行符：CRLF/CR -> LF，避免 CR 残留导致换行异常 */
function normalizeNewlines(s) {
  return String(s == null ? '' : s).replace(/\r\n?/g, '\n');
}
function escJsStr(s) {
  var js = String(s == null ? '' : s).replace(/\\/g, '\\\\').replace(/'/g, "\\'");
  return escText(js);
}

/* ---------- 时间格式化：YYYY-MM-DD HH:mm:ss ---------- */
function fmtTime(ms) {
  if (ms == null || ms === '') return '-';
  var d = new Date(Number(ms));
  if (isNaN(d.getTime())) return '-';
  function p(n) { return (n < 10 ? '0' : '') + n; }
  return d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate()) +
    ' ' + p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
}

/* ---------- 名称边界（≤512 字符） ---------- */
var NAME_MAX_LEN = 512;
function __nameErrs(name) {
  var errs = [];
  var s = (name == null) ? '' : String(name);
  if (!s) errs.push('name 不可为空');
  else if (s.length > NAME_MAX_LEN) errs.push('name 长度不能超过 ' + NAME_MAX_LEN + ' 字符');
  return errs;
}

/** 名称 → 文件名 slug（D5：不可含路径分隔符 / `..`） */
function slugName(name) {
  return String(name == null ? '' : name).trim()
    .replace(/\s+/g, '_')
    .replace(/[\\/:*?"<>|]+/g, '_')
    .replace(/\.{2,}/g, '_')
    .replace(/^\.+/, '')
    .toLowerCase() || 'client';
}

function __uid32() {
  var chars = '0123456789abcdef', s = '';
  for (var i = 0; i < 32; i++) s += chars[Math.floor(Math.random() * 16)];
  return s;
}

/* ==================== 数据缓存（原地刷新，保持引用稳定） ==================== */
var CLIENTS = [], OPS = [], WORKFLOWS = [], JOBS = [], RUNS = [];
var SETTINGS = { general: {}, history: {}, worker: {}, runner: {}, scheduler: {}, log: {}, client: {}, op: {}, workflow: {}, engine: {} };
var CLIENT_BY_ID = {}, CLIENT_BY_NAME = {};
var OP_BY_ID = {}, OP_BY_NAME = {};
var WORKFLOW_BY_ID = {}, WORKFLOW_BY_NAME = {};
var JOB_BY_ID = {}, JOB_BY_NAME = {};
var RUN_BY_ID = {};

function __refill(arr, items) {
  arr.length = 0;
  (items || []).forEach(function (x) { arr.push(x); });
}
function __clearMap(m) { Object.keys(m).forEach(function (k) { delete m[k]; }); }
function __rebuildMaps() {
  // 原地清空+填充（保持对象引用稳定：页面可能持有 OP_BY_NAME / OP_LIB 等别名）
  __clearMap(CLIENT_BY_ID); __clearMap(CLIENT_BY_NAME);
  CLIENTS.forEach(function (c) { CLIENT_BY_ID[c.clientId] = c; CLIENT_BY_NAME[c.name] = c; });
  __clearMap(OP_BY_ID); __clearMap(OP_BY_NAME);
  OPS.forEach(function (o) { OP_BY_ID[o.opId] = o; OP_BY_NAME[o.name] = o; });
  __clearMap(WORKFLOW_BY_ID); __clearMap(WORKFLOW_BY_NAME);
  WORKFLOWS.forEach(function (w) { WORKFLOW_BY_ID[w.workflowId] = w; WORKFLOW_BY_NAME[w.name] = w; });
  __clearMap(JOB_BY_ID); __clearMap(JOB_BY_NAME);
  JOBS.forEach(function (j) { JOB_BY_ID[j.jobId] = j; JOB_BY_NAME[j.name] = j; });
  __clearMap(RUN_BY_ID);
  RUNS.forEach(function (r) { RUN_BY_ID[r.runId] = r; });
}
function __upsert(arr, mapId, item, idKey) {
  if (!item || !item[idKey]) return;
  var i = arr.findIndex(function (x) { return x[idKey] === item[idKey]; });
  if (i >= 0) arr[i] = item; else arr.unshift(item);
  __rebuildMaps();
}
function __removeById(arr, mapId, id, idKey) {
  var i = arr.findIndex(function (x) { return x[idKey] === id; });
  if (i >= 0) arr.splice(i, 1);
  __rebuildMaps();
}

/* 缓存刷新规则（按请求路径/方法）
   - 列表页数据不再进全局缓存；这里只缓存 options（下拉/选择器）与详情
   - CLIENTS / OPS / WORKFLOWS / JOBS = options 全量（最多 1000 条/页，超出自动翻页）
   - RUNS 仅保存详情 upsert，不承接列表分页结果 */
var __optionsLoaded = { clients: false, ops: false, workflows: false, jobs: false };
var __settingsMetaLoaded = false;

function __basePath(path) {
  return String(path || '').split('?')[0];
}

function __refreshCache(path, method, data) {
  var m = (method || 'GET').toUpperCase();
  var base = __basePath(path);
  var parts = base.split('/').filter(Boolean);   // ['api','clients',':id','export']
  var res = data;
  if (!res || typeof res !== 'object') { __rebuildMaps(); return; }
  // 变更类响应：把返回实体 upsert（删除走 ok:true 且 404 兜底由页面处理）
  if (m !== 'GET') {
    if (parts[1] === 'clients' && parts.length === 2 && res.clientId) { __upsert(CLIENTS, null, res, 'clientId'); }
    else if (parts[1] === 'ops' && parts.length === 2 && res.opId) { __upsert(OPS, null, res, 'opId'); }
    else if (parts[1] === 'workflows' && parts.length === 2 && res.workflowId) { __upsert(WORKFLOWS, null, res, 'workflowId'); }
    else if (parts[1] === 'jobs' && parts.length === 2 && res.jobId) { __upsert(JOBS, null, res, 'jobId'); }
    else if (parts[1] === 'runs' && parts.length === 3 && res.runId) { __upsert(RUNS, null, res, 'runId'); }
    else if (parts[1] === 'clients' && m === 'DELETE') { __removeById(CLIENTS, null, parts[2], 'clientId'); }
    else if (parts[1] === 'ops' && m === 'DELETE') { __removeById(OPS, null, parts[2], 'opId'); }
    else if (parts[1] === 'workflows' && m === 'DELETE') { __removeById(WORKFLOWS, null, parts[2], 'workflowId'); }
    else if (parts[1] === 'jobs' && m === 'DELETE') { __removeById(JOBS, null, parts[2], 'jobId'); }
    __rebuildMaps();
    return;
  }
  // GET：options 列表（带 keyword 的 OP 库搜索不覆盖 options 缓存）
  var isKeywordQuery = String(path).indexOf('keyword=') >= 0;
  if (base === '/api/clients/options') { __refill(CLIENTS, listItems(res)); __optionsLoaded.clients = true; }
  else if (base === '/api/ops/options' && !isKeywordQuery) { __refill(OPS, listItems(res)); __optionsLoaded.ops = true; }
  else if (base === '/api/workflows/options') { __refill(WORKFLOWS, listItems(res)); __optionsLoaded.workflows = true; }
  else if (base === '/api/jobs/options') { __refill(JOBS, listItems(res)); __optionsLoaded.jobs = true; }
  else if (parts[1] === 'clients' && parts[2] && !parts[3] && res.clientId) { __upsert(CLIENTS, null, res, 'clientId'); }
  else if (parts[1] === 'workflows' && parts[2] && !parts[3] && res.workflowId) { __upsert(WORKFLOWS, null, res, 'workflowId'); }
  else if (parts[1] === 'jobs' && parts[2] && !parts[3] && res.jobId) { __upsert(JOBS, null, res, 'jobId'); }
  else if (parts[1] === 'ops' && parts[2] && !parts[3] && res.opId) { __upsert(OPS, null, res, 'opId'); }
  else if (parts[1] === 'runs' && parts[2] && !parts[3] && res.runId) { __upsert(RUNS, null, res, 'runId'); }
  else if (base === '/api/settings') {
    // __meta 段（只读/上限/枚举元数据）单独填充全局，不进 SETTINGS 配置缓存
    __applySettingsMeta(res.__meta);
    __settingsMetaLoaded = true;
    Object.keys(SETTINGS).forEach(function (k) { delete SETTINGS[k]; });
    Object.keys(res).forEach(function (k) {
      if (k === '__meta') return;
      SETTINGS[k] = res[k];
    });
  }
  __rebuildMaps();
}

/* ==================== HTTP 适配（页面继续以 mockFetch 名调用） ==================== */
function mockFetch(path, options) {
  var opts = Object.assign({}, options || {});
  opts.method = (opts.method || 'GET').toUpperCase();
  if (opts.body && typeof opts.body !== 'string') opts.body = JSON.stringify(opts.body);
  if (opts.body) opts.headers = Object.assign({ 'Content-Type': 'application/json' }, opts.headers || {});
  return fetch(path, opts).then(function (resp) {
    return resp.json().catch(function () { return null; }).then(function (data) {
      try { __refreshCache(path, opts.method, data); } catch (e) { /* 缓存刷新失败不影响响应 */ }
      return data;
    });
  });
}

/* ==================== 按需加载（页面只用自己列表；详情/引用数据懒加载） ==================== */
var __loads = {};
var __workspaces = [];
var __workspacesLoaded = false;

function __once(key, fn) {
  if (__loads[key]) return __loads[key];
  var p = fn();
  __loads[key] = p;
  p.then(function () { delete __loads[key]; }, function () { delete __loads[key]; });
  return p;
}

/** options 拉取：按 1000 条/页循环，直到取满 total（统一上限） */
function __fetchAllOptions(path, arr, loadedKey) {
  if (loadedKey && __optionsLoaded[loadedKey]) return Promise.resolve(arr);
  return __once(path, function () {
    var all = [];
    function next(page) {
      return mockFetch(path + '?page=' + page + '&pageSize=1000').then(function (res) {
        if (!res || res.error) throw new Error(errorText(res) || '加载选项失败');
        var items = listItems(res);
        all = all.concat(items);
        var total = Number(res.total || 0);
        if (items.length && all.length < total) return next(page + 1);
        __refill(arr, all);
        if (loadedKey) __optionsLoaded[loadedKey] = true;
        return arr;
      });
    }
    return next(1);
  });
}

/** Client options（下拉/选择器；不含列表分页） */
function ensureClients() {
  return __fetchAllOptions('/api/clients/options', CLIENTS, 'clients');
}

/** OP options（仅 id/name/type/version 等摘要，不含 content / workspace / inputs / outputs） */
function ensureOps() {
  return __fetchAllOptions('/api/ops/options', OPS, 'ops');
}

/** Workflow options（不含 nodes / edges / inputs / outputs） */
function ensureWorkflows() {
  return __fetchAllOptions('/api/workflows/options', WORKFLOWS, 'workflows');
}

/** Job options（不含 inputs） */
function ensureJobs() {
  return __fetchAllOptions('/api/jobs/options', JOBS, 'jobs');
}

/** 最近工作区列表（编辑器打开时加载） */
function ensureWorkspaces() {
  if (__workspacesLoaded) return Promise.resolve(__workspaces);
  return __once('workspaces', function () {
    return mockFetch('/api/workspaces').then(function (res) {
      __workspaces = (res && res.items) || res || [];
      __workspacesLoaded = true;
      return __workspaces;
    });
  });
}

/** 配置 __meta（仅 OP 导入上限等场景按需读取） */
function ensureSettingsMeta() {
  if (__settingsMetaLoaded) return Promise.resolve(SETTINGS);
  return __once('settings', function () {
    return mockFetch('/api/settings').then(function (res) {
      if (res && res.__meta) __settingsMetaLoaded = true;
      return res;
    });
  });
}

/** 单对象全量详情：列表摘要不含重字段时按 id 拉取，并在缓存中 upsert */
function ensureOpDetail(opId) {
  var cur = OP_BY_ID[opId];
  if (cur && cur.content !== undefined) return Promise.resolve(cur);
  return __once('op:' + opId, function () {
    return mockFetch('/api/ops/' + encodeURIComponent(opId));
  });
}

/** Client 详情：options 只含 clientId/name/type，编辑/复制前补齐 clientEnv 等字段 */
function ensureClientDetail(clientId) {
  var cur = CLIENT_BY_ID[clientId];
  if (cur && cur.clientEnv !== undefined && cur.binaryPath !== undefined) return Promise.resolve(cur);
  return __once('client:' + clientId, function () {
    return mockFetch('/api/clients/' + encodeURIComponent(clientId)).then(function (res) {
      if (res && res.clientId) __upsert(CLIENTS, null, res, 'clientId');
      return res;
    });
  });
}

function ensureWorkflowDetail(workflowId) {
  var cur = WORKFLOW_BY_ID[workflowId];
  if (cur && Array.isArray(cur.nodes) && cur.inputs !== undefined) return Promise.resolve(cur);
  return __once('workflow:' + workflowId, function () {
    return mockFetch('/api/workflows/' + encodeURIComponent(workflowId));
  });
}

function ensureJobDetail(jobId) {
  var cur = JOB_BY_ID[jobId];
  if (cur && cur.inputs !== undefined) return Promise.resolve(cur);
  return __once('job:' + jobId, function () {
    return mockFetch('/api/jobs/' + encodeURIComponent(jobId));
  });
}

/* ==================== 计算字段（与后端口径一致的本地等价实现） ==================== */

/** Job 列表的 targetName：join OP / Workflow 名称 */
function targetNameOf(job) {
  if (!job) return '';
  if (job.targetName) return job.targetName;
  if (!job.target) return '';
  if (job.target.kind === 'op') {
    var op = OP_BY_ID[job.target.opId];
    return op ? op.name : '(已删除)';
  }
  var wf = WORKFLOW_BY_ID[job.target.workflowId];
  return wf ? wf.name : '(已删除)';
}

/** Job 最近一次执行摘要（列表响应已含 lastRun） */
function lastRunOfJob(job) {
  return (job && job.lastRun) || null;
}

/** Job 列表项 lastRun 摘要（固定 5 字段） */
function lastRunSummaryOf(job) {
  return lastRunOfJob(job);
}

/** Job.needsUpdate（与后端 needs-update 接口同口径；列表响应已含 needsUpdate 字段时优先） */
function needsUpdateOfJob(job) {
  if (!job || !job.target) return false;
  if (job.needsUpdate != null) return job.needsUpdate;
  if (job.target.kind === 'op') {
    var op = OP_BY_ID[job.target.opId];
    if (!op) return true;
    return parseInt(job.target.opVersion, 10) !== parseInt(op.version, 10);
  }
  var wf = WORKFLOW_BY_ID[job.target.workflowId];
  if (!wf) return true;
  if (wf.needsUpdate) return true;
  return parseInt(job.target.workflowVersion, 10) !== parseInt(wf.version, 10);
}

/** Workflow 需更新节点（引用 OP 不存在或 opVersion 不等） */
function outdatedNodesOf(wf) {
  var outs = [];
  if (!wf) return outs;
  (wf.nodes || []).forEach(function (n) {
    if (n.kind !== 'op') return;
    var def = OP_BY_ID[n.opId];
    if (!def || parseInt(n.opVersion, 10) !== parseInt(def.version, 10)) outs.push(n.workflowNodeId);
  });
  return outs;
}

/** 「失败节点/重试起点」列：优先后端锚点，其次兼容旧 failedStep */
function retryAnchorsOf(run) {
  return (run && run.retryAnchors) || [];
}

function failedStepOf(run) {
  if (!run) return null;
  var anchors = retryAnchorsOf(run);
  if (anchors.length) return anchors[0];
  if (run.failedStep !== undefined) return run.failedStep;
  if (!run.steps) return null;
  if (run.status === 'success') return null;
  var fails = run.steps.filter(function (s) { return s.status === 'failed' || s.status === 'timeout'; });
  return fails.length ? fails[fails.length - 1] : null;
}

/** 同一 step 的多条执行记录，按 (activationSeq, retrySeq) 降序 */
function stepRecordsOf(run, stepId) {
  return (run.steps || []).filter(function (s) { return s.stepId === stepId; })
    .sort(function (a, b) { return (b.activationSeq - a.activationSeq) || (b.retrySeq - a.retrySeq); });
}

/** 该 step 的最终记录（最后一条为准） */
function lastRecordOf(run, stepId) {
  var list = stepRecordsOf(run, stepId);
  return list.length ? list[0] : null;
}

/** RunResult（不落库，按 steps 末条聚合） */
function runResultOf(run) {
  if (!run || !(run.steps || []).length) return null;
  var last = run.steps[run.steps.length - 1];
  var res = { outputs: last.outputs || {} };
  if (run.target && run.target.kind === 'op') {
    res.rawOutput = last.rawOutput || '';
    res.error = (last.error == null ? null : last.error);
    res.exitCode = (last.exitCode == null ? null : last.exitCode);
    res.timedOut = last.timedOut === true;
  }
  res.durationMs = (last.durationMs == null ? null : last.durationMs);
  return res;
}

/* ---------- 重跑 / 重试前提 ---------- */
var TERMINAL_STATUS = { success: 1, failed: 1, timeout: 1, cancelled: 1 };

function targetExists(target) {
  if (!target) return false;
  if (target.kind === 'op') {
    if (!__optionsLoaded.ops) return true;   // 运行历史页未加载 OP options 时不做本地否定判定，交给后端 404 兜底
    return !!OP_BY_ID[target.opId];
  }
  if (!__optionsLoaded.workflows) return true;
  return !!WORKFLOW_BY_ID[target.workflowId];
}

function canRerunOf(run) {
  if (!run) return { ok: false, reason: 'Run 不存在' };
  if (!TERMINAL_STATUS[run.status]) return { ok: false, reason: 'Run 未结束（waiting / running / terminating）' };
  if (!targetExists(run.target)) return { ok: false, reason: 'TARGET_NOT_FOUND' };
  return { ok: true, reason: null };
}

/** 重试资格：后端 canRetry 为权威；本地占位改用锚点，不再用 failed/timeout step 判断。 */
function canRetryOf(run) {
  if (!run) return { ok: false, reason: 'Run 不存在' };
  if (run.canRetry !== undefined) return { ok: !!run.canRetry, reason: run.canRetryReason || null };
  if (!TERMINAL_STATUS[run.status]) return { ok: false, reason: 'Run 未结束，无法重试。' };
  if (run.status === 'success') return { ok: false, reason: 'Workflow 已成功，不存在可重试的阻塞节点。' };
  if (run.status === 'timeout') return { ok: false, reason: '存量 timeout Run 不可重试。' };
  if (!(run.target && run.target.kind === 'workflow')) return { ok: false, reason: '仅 Workflow 支持重试。' };
  if (!__optionsLoaded.workflows) return { ok: false, reason: '正在检查重试条件…' };
  var wf = WORKFLOW_BY_ID[run.target.workflowId];
  if (!wf) return { ok: false, reason: '版本已更新，无法重试。请使用 [重跑]。' };
  if (wf.needsUpdate) return { ok: false, reason: 'Workflow 或 Job 需要更新，无法重试。' };
  var job = run.jobId ? JOB_BY_ID[run.jobId] : null;
  if (job && needsUpdateOfJob(job)) return { ok: false, reason: 'Workflow 或 Job 需要更新，无法重试。' };
  if (run.target.workflowVersion !== wf.version) return { ok: false, reason: '版本已更新，无法重试。请使用 [重跑]。' };
  if (!retryAnchorsOf(run).length) return { ok: false, reason: '没有可重试的阻塞节点。' };
  return { ok: true, reason: null };
}

/* ---------- 配置元数据（唯一来源 = GET /api/settings 响应的 __meta 段，前端不硬编码） ---------- */
var READONLY_SETTING_KEYS = [];   // 只读配置键（__meta.readonly）
var SETTING_LIMITS = {};          // { 'group.key': 上限数值 }（__meta.limits）
var ENUM_OPTIONS = {};            // { 'group.key': [可选值...] }（__meta.enums）

/** 从响应 __meta 段填充元数据全局（原地更新，保持引用稳定） */
function __applySettingsMeta(meta) {
  if (!meta || typeof meta !== 'object') return;
  if (Array.isArray(meta.readonly)) READONLY_SETTING_KEYS = meta.readonly.slice();
  if (meta.limits && typeof meta.limits === 'object') {
    Object.keys(SETTING_LIMITS).forEach(function (k) { delete SETTING_LIMITS[k]; });
    Object.keys(meta.limits).forEach(function (k) { SETTING_LIMITS[k] = meta.limits[k]; });
  }
  if (meta.enums && typeof meta.enums === 'object') {
    Object.keys(ENUM_OPTIONS).forEach(function (k) { delete ENUM_OPTIONS[k]; });
    Object.keys(meta.enums).forEach(function (k) { ENUM_OPTIONS[k] = meta.enums[k]; });
  }
}

/** OP 类型 → 可选 Client 列表（按类型过滤） */
function clientsForOpType(type) {
  return CLIENTS.filter(function (c) { return c.type === type; });
}

/* ---------- Workflow DAG 校验（前端校验弹窗用；与后端 /validate 同规则子集） ---------- */
var WF_LOOP_EDGE_CONDITION = 'on_failure';

function __reachableSet(root, adj) {
  var seen = {};
  if (!root || adj[root] === undefined) return seen;
  var stack = [root];
  while (stack.length) {
    var cur = stack.pop();
    if (seen[cur]) continue;
    seen[cur] = true;
    (adj[cur] || []).forEach(function (t) { stack.push(t); });
  }
  return seen;
}

function __findWfCycle(nodes, edges, adj) {
  var labelMap = {};
  nodes.forEach(function (n) { labelMap[n.workflowNodeId] = n.label || n.workflowNodeId; });
  var g = {};
  nodes.forEach(function (n) { g[n.workflowNodeId] = []; });
  edges.forEach(function (e) {
    if (adj[e.from] === undefined || adj[e.to] === undefined) return;
    if (e.condition === WF_LOOP_EDGE_CONDITION) return;   // 回跳边不算环
    g[e.from].push(e.to);
  });
  var state = {}, path = [], found = null;
  var visit = function (id) {
    if (found) return;
    state[id] = 1;
    path.push(id);
    (g[id] || []).forEach(function (to) {
      if (found) return;
      if (state[to] === 1) found = path.slice(path.indexOf(to)).concat([to]);
      else if (!state[to]) visit(to);
    });
    if (!found) { state[id] = 2; path.pop(); }
  };
  nodes.forEach(function (n) { if (!found && !state[n.workflowNodeId]) visit(n.workflowNodeId); });
  if (!found) return null;
  return found.map(function (id) { return labelMap[id]; }).join(' → ');
}

function validateWorkflowOf(wf) {
  if (!wf) return { valid: false, errors: ['Workflow 不存在'] };
  var errors = [];
  var nodes = wf.nodes || [];
  var edges = wf.edges || [];
  var ofKind = function (k) { return nodes.filter(function (n) { return n.kind === k; }); };
  var starts = ofKind('start'), ends = ofKind('end'), opNodes = ofKind('op');
  if (!starts.length) errors.push('Workflow 缺少 Start 节点');
  else if (starts.length > 1) errors.push('Workflow 只能有一个 Start 节点（当前 ' + starts.length + ' 个）');
  if (!ends.length) errors.push('Workflow 缺少 End 节点');
  else if (ends.length > 1) errors.push('Workflow 只能有一个 End 节点（当前 ' + ends.length + ' 个）');
  var sid = starts.length ? starts[0].workflowNodeId : null;
  var eid = ends.length ? ends[0].workflowNodeId : null;
  var inDeg = {}, outDeg = {}, adj = {}, rev = {};
  nodes.forEach(function (n) {
    inDeg[n.workflowNodeId] = 0; outDeg[n.workflowNodeId] = 0;
    adj[n.workflowNodeId] = []; rev[n.workflowNodeId] = [];
  });
  var dangling = 0;
  edges.forEach(function (e) {
    if (adj[e.from] === undefined || rev[e.to] === undefined) { dangling++; return; }
    outDeg[e.from]++; inDeg[e.to]++;
    adj[e.from].push(e.to); rev[e.to].push(e.from);
  });
  if (dangling) errors.push('有 ' + dangling + ' 条连线引用了不存在的节点');
  if (sid) {
    if (inDeg[sid] > 0) errors.push('Start 节点不能有入边');
    if (outDeg[sid] === 0) errors.push('Start 节点至少需要一条出边');
  }
  if (eid) {
    if (outDeg[eid] > 0) errors.push('End 节点不能有出边');
    if (inDeg[eid] === 0) errors.push('End 节点至少需要一条入边');
  }
  var reach = __reachableSet(sid, adj);
  var toEnd = __reachableSet(eid, rev);
  opNodes.forEach(function (n) {
    var lbl = n.label || n.workflowNodeId;
    if (!reach[n.workflowNodeId]) errors.push('节点 ' + lbl + ' 从 Start 不可达');
    if (!toEnd[n.workflowNodeId]) errors.push('节点 ' + lbl + ' 无法到达 End');
  });
  var cyc = __findWfCycle(nodes, edges, adj);
  if (cyc) errors.push('DAG 存在环 ' + cyc + '（回跳请用 on_failure 条件边 + 重试）');
  var wfInputUsed = {};
  opNodes.forEach(function (n) {
    var lbl = n.label || n.workflowNodeId;
    var opDef = OP_BY_ID[n.opId];
    if (!opDef) { errors.push('节点 ' + lbl + ' 引用的 OP 不存在'); return; }
    var bindings = n.bindings || {};
    if (!opDef.inputs) return;   // options 摘要未含 inputs：跳过本地入参校验，保存时由后端兜底
    (opDef.inputs || []).forEach(function (i) {
      if (i.required !== true) return;
      if (!bindings[i.name]) errors.push('节点 ' + lbl + ' 的 required 入参 ' + i.name + ' 没有来源');
    });
    Object.keys(bindings).forEach(function (k) {
      var b = bindings[k] || {};
      if (b.kind === 'workflow_input') wfInputUsed[b.inputName] = true;
    });
  });
  (wf.inputs || []).forEach(function (i) {
    if (i.required === true && !wfInputUsed[i.name]) errors.push('Workflow 的 required 入参 ' + i.name + ' 没有来源');
  });
  opNodes.forEach(function (n) {
    if ((inDeg[n.workflowNodeId] || 0) <= 1) return;
    var opDef = OP_BY_ID[n.opId];
    if (!opDef || !opDef.inputs) return;
    (opDef.inputs || []).forEach(function (i) {
      if (i.required !== true) return;
      var b = (n.bindings || {})[i.name];
      if (!b || !b.kind) {
        errors.push('节点 ' + (n.label || n.workflowNodeId) + ' 有 ' + inDeg[n.workflowNodeId] + ' 条入边，required 入参 ' + i.name + ' 没有明确汇聚来源');
      }
    });
  });
  return { valid: errors.length === 0, errors: errors };
}

/* ==================== W9：剪贴板复制（正文 / 输出右上角复制按钮共用） ====================
   换行符纪律：统一 \r\n → \n，避免 Windows 源输出粘贴后出现双换行或被部分编辑器折叠为无换行；
   优先 navigator.clipboard（安全上下文），失败回退 execCommand（http 部署到 IP 时不可用 clipboard API）。 */
function copyTextToClipboard(text) {
  var t = String(text == null ? '' : text).replace(/\r\n/g, '\n');
  function fallback() {
    try {
      var ta = document.createElement('textarea');
      ta.value = t;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.left = '-9999px';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.focus();
      ta.select();
      var ok = false;
      try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
      document.body.removeChild(ta);
      return ok;
    } catch (e) { return false; }
  }
  if (navigator.clipboard && navigator.clipboard.writeText) {
    return navigator.clipboard.writeText(t).then(function () { return true; }, function () { return fallback(); });
  }
  return Promise.resolve(fallback());
}

/* 复制按钮点击：btn 所在 .copy-wrap 内的 .copy-source（pre 块读 textContent 原样换行，textarea 读 value）。
   成功后按钮短暂变为 ✓ 反馈。 */
function copyFromWrap(btn) {
  var wrap = btn.closest('.copy-wrap');
  var src = wrap ? wrap.querySelector('.copy-source') : null;
  if (!src) return;
  var t = (src.tagName === 'TEXTAREA') ? src.value : src.textContent;
  copyTextToClipboard(t).then(function (ok) {
    btn.classList.add(ok ? 'copied' : 'copy-failed');
    btn.textContent = ok ? '✓' : '✕';
    btn.title = ok ? '已复制' : '复制失败';
    setTimeout(function () {
      btn.classList.remove('copied');
      btn.classList.remove('copy-failed');
      btn.textContent = '⧉';
      btn.title = '复制到剪贴板';
    }, 1200);
  });
}
