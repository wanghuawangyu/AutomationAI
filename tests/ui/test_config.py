# -*- coding: utf-8 -*-
"""TC-S1 配置管理 + 系统模块（接口层）"""
import json
import os
import sqlite3
import time

from conftest import wait_for


def test_tc_s1_settings_and_system(ctx):
    # 1. GET /api/system/status
    st, s = ctx.api('/api/system/status')
    assert st == 200 and s['status'] == 'running'
    int(s['uptimeMs'])
    assert s['activeRuns'] == 0

    # 2. GET /api/system/version
    st, v = ctx.api('/api/system/version')
    assert st == 200 and v == {'version': '0.1.0'}

    # 3. GET /api/settings
    st, cfg = ctx.api('/api/settings')
    assert st == 200
    assert os.path.isabs(cfg['runDir'].replace('/', '\\'))
    assert os.path.isabs(cfg['general']['db_path'])
    assert cfg['general']['db_path'].endswith('data.db')
    assert cfg['worker']['worker_pool_size'] == '15'
    assert cfg['worker']['worker_max_concurrency'] == '15'
    assert cfg['general']['config_version'] == '1'
    assert isinstance(cfg['general']['poll_interval_ms'], str)
    # 3.1 恒 200（无错误分支）

    # 4. PUT 正常项 + 写回文件
    st, cfg2 = ctx.api('/api/settings', 'PUT', {'log': {'log_level': 'debug'}})
    assert st == 200 and cfg2['log']['log_level'] == 'debug'
    disk = json.load(open(os.path.join(ctx.run_dir, 'ai-automation.json'), encoding='utf-8'))
    assert disk['log']['log_level'] == 'debug'

    # 4.1 只读项拒绝（逐个）
    for g, k in [('general', 'db_path'), ('general', 'workspace_root'),
                 ('general', 'config_version'), ('general', 'db_version')]:
        st, r = ctx.api('/api/settings', 'PUT', {g: {k: 'hack'}})
        assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR', (g, k, st, r)
        assert '只读' in r['error']['message']
    st, cfg3 = ctx.api('/api/settings')
    assert cfg3['general']['db_path'] == cfg['general']['db_path']

    # 4.2 上限拒绝 + 边界
    for body, key in [
        ({'history': {'job_queue_waiting_max': '1001'}}, 'waiting'),
        ({'workflow': {'workflow_max_nodes': '1001'}}, 'nodes'),
        ({'history': {'history_max_age_days': '181'}}, 'age'),
        ({'history': {'job_queue_running_max': '11'}}, 'running'),
        ({'runner': {'runner_poll_interval_ms': '60001'}}, 'poll'),
    ]:
        st, r = ctx.api('/api/settings', 'PUT', body)
        assert st == 400, (key, st, r)
    st, r = ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '1000'}})
    assert st == 200
    ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '20'}})

    # 4.3 max_loop_multiplier：0 不受限；10001 → 400
    st, r = ctx.api('/api/settings', 'PUT', {'engine': {'max_loop_multiplier': '0'}})
    assert st == 200
    st, r = ctx.api('/api/settings', 'PUT', {'engine': {'max_loop_multiplier': '10001'}})
    assert st == 400

    # 4.4 键/值非法；空对象 → 200 不更新
    st, r = ctx.api('/api/settings', 'PUT', {'general': {'no_such_key': '1'}})
    assert st == 400
    st, r = ctx.api('/api/settings', 'PUT', {'log': {'log_level': 'verbose'}})
    assert st == 400
    st, before = ctx.api('/api/settings')
    st, r = ctx.api('/api/settings', 'PUT', {})
    assert st == 200
    st, after = ctx.api('/api/settings')
    assert after == before

    # 5. reset：默认值；只读项不参与
    ctx.api('/api/settings', 'PUT', {'log': {'log_level': 'warn'}})
    st, reset = ctx.api('/api/settings/reset', 'POST')
    assert st == 200
    assert reset['log']['log_level'] == 'info'
    assert reset['history']['job_queue_waiting_max'] == '20'
    assert reset['engine']['max_loop_multiplier'] == '0'
    assert reset['general']['db_path'] == cfg['general']['db_path']
    assert reset['worker']['worker_pool_size'] == '15'

    # 6. workspaces：去重 + 最近使用倒序 + limit/keyword
    db = os.path.join(ctx.run_dir, 'data', 'data.db')
    conn = sqlite3.connect(db)
    now = int(time.time() * 1000)
    for i, (rid, ws, ago) in enumerate([
        ('w1', '/data/ws-a', 5000), ('w2', '/data/ws-b', 4000), ('w3', '/data/ws-a', 1000),
    ]):
        conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                     " VALUES(?,?, 'virtual', NULL, 'single_op', 'op', 'o', 1, 'n', 'n', '{}', ?, 'success', ?, ?)",
                     (rid, 'j' + rid, ws, str(now - ago), str(now - ago)))
    conn.commit(); conn.close()
    st, r = ctx.api('/api/workspaces')
    assert st == 200
    assert r['items'][0] == '/data/ws-a'        # 最近使用在前（w3 创建于 now-1000）
    assert r['items'][1] == '/data/ws-b'
    assert r['items'].count('/data/ws-a') == 1  # 去重
    st, r = ctx.api('/api/workspaces?limit=1')
    assert r['items'] == ['/data/ws-a']
    st, r = ctx.api('/api/workspaces?keyword=ws-b')
    assert r['items'] == ['/data/ws-b']
    st, r = ctx.api('/api/workspaces?limit=abc')
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR'

    # 7. 落盘核对：派生/只读项不落 JSON
    disk = json.load(open(os.path.join(ctx.run_dir, 'ai-automation.json'), encoding='utf-8'))
    for k in ('db_path', 'workspace_root', 'db_version', 'worker_pool_size', 'worker_max_concurrency'):
        flat = json.dumps(disk, ensure_ascii=False)
        assert k not in disk.get('general', {}) and k not in disk.get('worker', {})
