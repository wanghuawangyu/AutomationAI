# UT-settings：settings 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/settings.rs` |
| 模块路径 | `crate::settings` |
| 测试文件 | `src/tests/settings.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/settings.rs"] mod tests;` |
| 用例数 | 12 |
| 覆盖项 | `Settings::load`、`derive_worker`、`get_str` / `get_num` / `get_bool`、`update`、`reset`、`write_back`、`settings_json`、`defaults_json`、`set_only`（私有） |
| 未覆盖项 | 原子写回的崩溃中断窗口（见 §7） |

## 2. 被测范围

settings 的配置管理层（crud-06）：唯一事实来源 `ai-automation.json` 的加载、校验、落盘口径，以及只读项/派生项的剥离规则。每个用例使用独立临时 `run_dir`，可并行执行。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（主依赖复用）
- 外部资源：`std::env::temp_dir()` 下的独立子目录（用后清理）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `Settings::load` | `fn(run_dir: &Path, db_version: i64) -> Settings` | `pub` | `ut_001` ~ `ut_004` |
| I-2 | `derive_worker` | `fn(&mut self)` | `pub` | `ut_005` |
| I-3 | `get_str` / `get_num` / `get_bool` | `fn(&self, dotted: &str) -> Option<String> / Option<i64> / bool` | `pub` | `ut_006` |
| I-4 | `Settings::update` | `fn(&mut self, body: &Value) -> Result<(), String>` | `pub` | `ut_007` ~ `ut_010` |
| I-5 | `reset` / `write_back` | `fn(&mut self) -> Result<(), String>` / `fn(&self) -> std::io::Result<()>` | `pub` | `ut_010` ~ `ut_011` |
| I-6 | `settings_json` | `fn(s: &Settings) -> Value` | `pub` | `ut_012` |

## 5. 用例明细

### ut_001_load_fresh_dir_defaults_and_persists

- 测试目标：全新目录加载时使用默认值并落盘，且落盘内容剥离只读项与派生项，正常路径
- 前置：空临时 `run_dir`，`db_version = 1`
- 步骤：
    1. 调用 `Settings::load(&rd, 1)`
        - 期望：`general.poll_interval_ms == 2000`、`history.job_queue_running_max == 10`
    2. 读取 `s.path` 指向的 JSON
        - 期望：`general` 下无 `db_path`、`worker` 下无 `worker_pool_size`

### ut_002_load_merges_disk_over_defaults

- 测试目标：磁盘已有配置覆盖默认值，未覆盖项用默认补齐，正常路径
- 前置：预置 `{"general":{"poll_interval_ms":"3000"},"workflow":{"workflow_max_nodes":"50"}}`
- 步骤：
    1. 调用 `Settings::load(&rd, 1)`
        - 期望：`poll_interval_ms == 3000`、`workflow_max_nodes == 50`
    2. 读取未覆盖项
        - 期望：`history.job_queue_running_max == 10`

### ut_003_load_corrupt_file_falls_back_with_bak

- 测试目标：配置文件损坏时按默认启动并保留 `.bak` 备份，异常
- 前置：`ai-automation.json` 内容为 `"{not-json"`
- 步骤：
    1. 调用 `Settings::load(&rd, 1)`
        - 期望：`poll_interval_ms == 2000`（默认值）
    2. 检查目录
        - 期望：存在 `ai-automation.json.bak`

### ut_004_load_forces_readonly_keys_from_rundir

- 测试目标：只读项不信任磁盘旧值，强制按 runDir 重新推导，状态/不变量
- 前置：预置 `db_path = D:\fake\db.sqlite`、`workspace_root = D:\fake\ws`
- 步骤：
    1. 调用 `Settings::load(&rd, 1)`
        - 期望：`db_path == <run_dir>\data\data.db`
    2. 读取 `workspace_root`
        - 期望：`<run_dir>\workspaces`

### ut_005_derive_worker_scales_with_running_max

- 测试目标：worker 池大小派生为 `ceil(running_max × 1.5)`，正常路径
- 前置：默认配置实例
- 步骤：
    1. 置 `history.job_queue_running_max = 10`，调用 `derive_worker()`
        - 期望：`worker.worker_pool_size == 15`
    2. 置 `history.job_queue_running_max = 1`，再次调用
        - 期望：`worker.worker_pool_size == 2`（ceil(1.5)）

### ut_006_getters_missing_paths

- 测试目标：getter 对缺失路径返回 None / false，已有项正常读取，边界
- 前置：默认配置实例
- 步骤：
    1. 调用 `get_str("nope.x")`
        - 期望：`None`
    2. 调用 `get_num("general.poll_interval_ms")`
        - 期望：`Some(2000)`
    3. 调用 `get_bool("workflow.workflow_auto_layout")`
        - 期望：`true`
    4. 调用 `get_bool("nope.flag")`
        - 期望：`false`

### ut_007_update_rejects_readonly_and_unknown

- 测试目标：update 拒绝只读项、未知分组、未知配置项，异常
- 前置：默认配置实例
- 步骤：
    1. 以 `{"general":{"db_path":"X"}}` 调用 `update`
        - 期望：`Err`，文本含「只读配置不可修改」
    2. 以 `{"nosuch":{"k":"1"}}` 调用
        - 期望：`Err`，文本含「未知配置分组」
    3. 以 `{"general":{"no_such_key":"1"}}` 调用
        - 期望：`Err`，文本含「未知配置项」

### ut_008_update_rejects_enum_bool_and_non_int

- 测试目标：枚举值、布尔值、非整数的类型校验，异常
- 前置：默认配置实例
- 步骤：
    1. 以 `{"log":{"log_level":"verbose"}}` 调用 `update`
        - 期望：`Err`，文本含「取值非法」
    2. 以 `{"workflow":{"workflow_auto_layout":"yes"}}` 调用
        - 期望：`Err`，文本含 `true/false`
    3. 以 `{"general":{"poll_interval_ms":"fast"}}` 调用
        - 期望：`Err`，文本含「须为整数」

### ut_009_update_enforces_limits_with_multiplier_zero_exempt

- 测试目标：数值上限拦截，且 `max_loop_multiplier = 0` 作为豁免值放行，边界
- 前置：临时 `run_dir` 加载的实例
- 步骤：
    1. 以 `{"op":{"op_import_max_bytes":"999999999"}}` 调用 `update`
        - 期望：`Err`，文本含「上限」
    2. 以 `{"engine":{"max_loop_multiplier":"0"}}` 调用 `update`
        - 期望：`Ok(())`
    3. 读取 `engine.max_loop_multiplier`
        - 期望：`Some(0)`

### ut_010_update_applies_and_persists_without_readonly

- 测试目标：合法 update 在内存生效并落盘，落盘内容剥离只读项，正常路径
- 前置：临时 `run_dir` 加载的实例
- 步骤：
    1. 以 `{"general":{"poll_interval_ms":"5000"}}` 调用 `update`
        - 期望：`Ok(())`，内存 `poll_interval_ms == 5000`
    2. 读取磁盘 JSON
        - 期望：`general.poll_interval_ms == "5000"`（字符串存储）
    3. 检查只读项
        - 期望：`general` 下无 `db_path`

### ut_011_reset_restores_defaults

- 测试目标：reset 后可配置项回默认、派生项重推导、只读项仍按 runDir，状态/不变量
- 前置：已将 `poll_interval_ms` 改为 `9999`
- 步骤：
    1. 调用 `reset()`
        - 期望：`Ok(())`
    2. 读取 `poll_interval_ms` 与 `worker_pool_size`
        - 期望：`2000`、`15`
    3. 读取 `db_path`
        - 期望：以 `data.db` 结尾

### ut_012_settings_json_meta_metadata

- 测试目标：`settings_json` 所有值为字符串，并携带 `__meta` 的只读/上限/枚举元数据，正常路径
- 前置：`defaults_json` 构造、`db_version = 7`
- 步骤：
    1. 调用 `settings_json(&s)`
        - 期望：`general.poll_interval_ms == "2000"`（字符串）
    2. 检查 `__meta.readonly`
        - 期望：数组长度等于 `READONLY_KEYS.len()`
    3. 检查 `__meta.limits["general.poll_interval_ms"]`
        - 期望：`60000`
    4. 检查 `__meta.enums["log.log_level"]`
        - 期望：`["debug","info","warn","error"]`

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `Settings::load` | 默认/合并/损坏兜底/只读重推导 | `ut_001` ~ `ut_004` | 已覆盖 |
| `derive_worker` | `ceil(1.5×)` 派生 | `ut_005` | 已覆盖 |
| getter | 缺失路径/已有项 | `ut_006` | 已覆盖 |
| `update` 校验族 | 只读/未知/枚举/布尔/上限/豁免 | `ut_007` ~ `ut_009` | 已覆盖 |
| `update` / `reset` 落盘 | 生效/剥离只读/回默认 | `ut_010` ~ `ut_011` | 已覆盖 |
| `settings_json` | 全字符串 + `__meta` 契约 | `ut_012` | 已覆盖 |

## 7. 未覆盖项与风险

- `__meta` 契约的 UI 消费（`settings.html` 不硬编码）由 `tests/ui/` 集成用例覆盖。
- 风险：原子写回（tmp + rename）的崩溃中断窗口未做模拟——需要文件系统故障注入，成本/收益不匹配，记录为已知边界。

## 8. 运行方式

```bash
cargo test settings::tests
cargo test
```