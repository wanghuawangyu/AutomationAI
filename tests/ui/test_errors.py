# -*- coding: utf-8 -*-
"""TC-E1 并发 / TC-E2 循环 / TC-E3 超时（错误族矩阵）"""
import json
import os
import sqlite3
import time

import pytest

from conftest import (FIXTURES, wait_for, next_minute_wait, seed_ops, seed_prompt_client, rows_text_runs,
                      create_job, create_workflow, node, api_request, op_id_of, client_id_of,
                      wf_id_of, job_id_of, wait_terminal, db_inject)

WS = '/path/to/workspace'


def _bash_client(ctx):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    st, cl = ctx.api('/api/clients', 'POST', {'name': 'bash-e', 'type': 'bash', 'binaryPath': 'C:/x', 'exitCodeSuccess': [0]})
    if st != 200:
        cl = [c for c in ctx.api('/api/clients?pageSize=1000')[1]['items'] if c['name'] == 'bash-e'][0]
    # 用真实 bash
    from conftest import BASH_PATH
    ctx.api('/api/clients/%s' % cl['clientId'], 'PUT',
            {'name': 'bash-e', 'type': 'bash', 'binaryPath': BASH_PATH, 'exitCodeSuccess': [0], 'description': None})
    return cl


def _mk_op(ctx, name, content, timeout=30):
    return create_op(ctx, name, 'bash', content, timeout_seconds=timeout)


def create_op(ctx, name, ctype, content, timeout_seconds=30, inputs=None, outputs=None, desc=''):
    body = {'name': name, 'type': ctype, 'content': content, 'timeoutSeconds': timeout_seconds,
            'inputs': inputs or [], 'outputs': outputs or [], 'description': desc}
    st, r = ctx.api('/api/ops', 'POST', body)
    assert st == 200, (st, r)
    return r


def _loop_wf(ctx, op_fail, op_ok, retry_cfg, name='wf_loop'):
    """§15.3 拓扑：Start→A；A🟢→End；A🔴→C；C🔵→A（回跳）"""
    st, cl = ctx.api('/api/clients?pageSize=1000')
    bash_id = [c for c in cl['items'] if c['type'] == 'bash'][0]['clientId']
    a_op = create_op(ctx, name + '_a', 'bash', 'exit 1', 30)
    c_op = create_op(ctx, name + '_c', 'bash', 'echo c_ok', 30)
    nodes = [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_a', 'op', opId=a_op['opId'], opVersion=1, clientId=bash_id,
             bindings={}, retry=retry_cfg),
        node('c' * 32, 'node_c', 'op', opId=c_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ]
    edges = [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_failure'},
        {'from': 'c' * 32, 'to': 'b' * 32, 'condition': 'always'},
        {'from': 'b' * 32, 'to': 'd' * 32, 'condition': 'on_success'},
    ]
    return create_workflow(ctx, name, nodes, edges)


def _run_wf(ctx, wf):
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                    {'inputs': {}, 'workspace': WS})
    assert st == 200, (st, r)
    return r['runId']


def _steps(ctx, run_id):
    return ctx.api('/api/runs/%s/steps' % run_id)[1]


def test_tc_e1a_waiting_cap(ctx, page, server):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    _bash_client(ctx)
    st, _ = ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '2'}})
    assert st == 200
    bash_id = client_id_of(ctx, 'bash-e')
    op_clean = op_id_of(ctx, 'op_bash_clean')
    # 注入 2 条 waiting（等效触顶）
    db = os.path.join(server.run_dir, 'data', 'data.db')
    conn = sqlite3.connect(db)
    now = str(int(time.time() * 1000))
    for i, rid in enumerate(['rw1', 'rw2']):
        conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                     " VALUES(?,'jw','virtual',NULL,'single_op','op',?,1,'op_bash_clean','op_bash_clean','{}',?,'waiting',?,?)",
                     (rid, op_clean, WS, now, now))
    conn.commit(); conn.close()
    # 2. 手动运行 Job → 409
    job = create_job(ctx, 'job_e1a', {'kind': 'op', 'opId': op_clean, 'opVersion': 1, 'clientId': bash_id},
                     {'kind': 'manual'}, concurrency='parallel')
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 409 and r['error']['code'] == 'CONCURRENCY_CONFLICT'
    # 3. 单次执行入口 → 409
    st, r = ctx.api('/api/ops/%s/execute' % op_clean, 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    assert st == 409 and r['error']['code'] == 'CONCURRENCY_CONFLICT'
    # 4. 释放一条 waiting → 200
    conn = sqlite3.connect(db)
    conn.execute("DELETE FROM job_runs WHERE run_id='rw1'")
    conn.commit(); conn.close()
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 200, (st, r)
    wait_terminal(page.context, server.base, r['runId'])
    # 5. cron 入口：触顶 → 本轮跳过（不报错、无 Run）
    ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '0'}})  # 触顶(0 表示 waiting≥0 即拒)
    sched = create_job(ctx, 'job_e1a_sched', {'kind': 'op', 'opId': op_clean, 'opVersion': 1, 'clientId': bash_id},
                       {'kind': 'schedule', 'cron': '* * * * *'})
    n0 = len(ctx.api('/api/runs')[1]['items'])
    next_minute_wait()
    time.sleep(2.5)
    runs = ctx.api('/api/runs')[1]['items']
    assert all(r['jobId'] != sched['jobId'] for r in runs), 'cron must skip at cap'
    # 6. 恢复默认
    ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '20'}})


def test_tc_e1b_skip_active(ctx, page, server):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e1b_slow', 'bash', 'sleep 2', 30)
    job = create_job(ctx, 'job_e1b', {'kind': 'op', 'opId': op['opId'], 'opVersion': 1, 'clientId': bash_id},
                     {'kind': 'manual'}, concurrency='skip')
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 200
    # 2. 再次运行 → 409
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 409 and r['error']['code'] == 'CONCURRENCY_CONFLICT'
    body = wait_terminal(page.context, server.base, r0 := _last_run_of(ctx, job['jobId']) or r['runId'])
    # 3. terminating 占名额（workflow target 场景）
    wf = create_workflow(ctx, 'wf_e1b', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_slow', 'op', opId=op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
    ])
    jobw = create_job(ctx, 'job_e1b_wf', {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': 1},
                      {'kind': 'manual'}, concurrency='skip')
    st, r = ctx.api('/api/jobs/%s/run' % jobw['jobId'], 'POST')
    assert st == 200
    run_id = r['runId']
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running', timeout=6000)
    st, _ = ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    assert st == 200
    st, s = ctx.api('/api/runs/%s/status' % run_id)
    assert s['status'] == 'terminating'
    # 4. terminating 期间再次运行 → 409
    st, r = ctx.api('/api/jobs/%s/run' % jobw['jobId'], 'POST')
    assert st == 409 and r['error']['code'] == 'CONCURRENCY_CONFLICT'
    # 5. 收敛后 → 200
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'cancelled'
    st, r = ctx.api('/api/jobs/%s/run' % jobw['jobId'], 'POST')
    assert st == 200


def _last_run_of(ctx, job_id):
    runs = [r for r in ctx.api('/api/runs')[1]['items'] if r['jobId'] == job_id]
    return runs[0]['runId'] if runs else None


def test_tc_e1c_delete_job_active_runs(ctx, page, server):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e1c_slow', 'bash', 'sleep 2', 30)
    job = create_job(ctx, 'job_e1c', {'kind': 'op', 'opId': op['opId'], 'opVersion': 1, 'clientId': bash_id},
                     {'kind': 'manual'})
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    run_id = r['runId']
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running', timeout=6000)
    # 2. running → 删除 409
    st, r = ctx.api('/api/jobs/%s' % job['jobId'], 'DELETE')
    assert st == 409 and r['error']['code'] == 'JOB_HAS_ACTIVE_RUNS'
    # 3. OP 运行中终止 → 409
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    assert st == 409 and r['error']['code'] == 'RUN_NOT_TERMINABLE'
    # 4. 终态后删除 → 200；Run 保留（名称快照）
    body = wait_terminal(page.context, server.base, run_id)
    st, _ = ctx.api('/api/jobs/%s' % job['jobId'], 'DELETE')
    assert st == 200
    st, d = ctx.api('/api/runs/%s' % run_id)
    assert st == 200 and d['name'] == 'job_e1c'


def test_tc_e1d_boundaries(ctx, page, server):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op_clean = op_id_of(ctx, 'op_bash_clean')
    # terminating 计入 activeRuns
    op_slow = create_op(ctx, 'op_e1d_slow', 'bash', 'sleep 2', 30)
    wf = create_workflow(ctx, 'wf_e1d', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_slow', 'op', opId=op_slow['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
    ])
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}, 'workspace': WS})
    run_id = r['runId']
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running', timeout=6000)
    ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    st, s = ctx.api('/api/system/status')
    assert s['activeRuns'] >= 1          # terminating 计入
    wait_terminal(page.context, server.base, run_id)
    st, s = ctx.api('/api/system/status')
    assert s['activeRuns'] == 0
    # waiting 触顶边界（-1 可运行）
    ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '1'}})
    st, r = ctx.api('/api/ops/%s/execute' % op_clean, 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    assert st == 200   # 0 < 1
    run_id2 = r['runId']
    wait_terminal(page.context, server.base, run_id2)
    st, r = ctx.api('/api/ops/%s/execute' % op_clean, 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    # 注入 1 条 waiting → 第二条触顶
    db = os.path.join(server.run_dir, 'data', 'data.db')
    conn = sqlite3.connect(db)
    now = str(int(time.time() * 1000))
    conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                 " VALUES('rw9','jw9','virtual',NULL,'single_op','op',?,1,'x','x','{}',?,'waiting',?,?)",
                 (op_clean, WS, now, now))
    conn.commit(); conn.close()
    st, r = ctx.api('/api/ops/%s/execute' % op_clean, 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    assert st == 409
    ctx.api('/api/settings', 'PUT', {'history': {'job_queue_waiting_max': '20'}})
    st, r = ctx.api('/api/ops/%s/execute' % op_clean, 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    assert st == 200
    wait_terminal(page.context, server.base, r['runId'])


# ---------- E2 循环 ----------

def test_tc_e2a_loop_failure_cap(ctx, page, server):
    _bash_client(ctx)
    retry = {'on': 'failure', 'max': 3, 'backoff': 'constant', 'interval': 50}
    wf = _loop_wf(ctx, None, None, retry)
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=40000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 9, len(a_steps)
    seqs = [(s['activationSeq'], s['retrySeq']) for s in a_steps]
    assert seqs == [(1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (2, 3), (3, 1), (3, 2), (3, 3)]


def test_tc_e2b_loop_no_retry_cap(ctx, page, server):
    _bash_client(ctx)
    wf = _loop_wf(ctx, None, None, None)
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=20000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 3
    assert all(s['retrySeq'] == 1 for s in a_steps)
    assert [s['activationSeq'] for s in a_steps] == [1, 2, 3]


def test_tc_e2c_loop_success_cap(ctx, page, server):
    _bash_client(ctx)
    retry = {'on': 'success', 'max': 3, 'backoff': 'constant', 'interval': 50}
    # A 恒成功：🟢→C(🔵→A 回跳) → 仅由回跳驱动；End 经 🔴(永不) → 由上限终止
    st, cl = ctx.api('/api/clients?pageSize=1000')
    bash_id = [c for c in cl['items'] if c['type'] == 'bash'][0]['clientId']
    a_op = create_op(ctx, 'wf_e2c_a', 'bash', 'echo a_ok', 30)
    c_op = create_op(ctx, 'wf_e2c_c', 'bash', 'echo c_ok', 30)
    wf = create_workflow(ctx, 'wf_e2c', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_a', 'op', opId=a_op['opId'], opVersion=1, clientId=bash_id, bindings={}, retry=retry),
        node('c' * 32, 'node_c', 'op', opId=c_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
        {'from': 'c' * 32, 'to': 'b' * 32, 'condition': 'always'},
        {'from': 'b' * 32, 'to': 'd' * 32, 'condition': 'on_failure'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=40000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 9


def test_tc_e2d_multiplier(ctx, page, server):
    _bash_client(ctx)
    retry = {'on': 'failure', 'max': 3, 'backoff': 'constant', 'interval': 50}
    wf = _loop_wf(ctx, None, None, retry, name='wf_e2d')
    # 1. max_loop_multiplier=2 → 2 次
    ctx.api('/api/settings', 'PUT', {'engine': {'max_loop_multiplier': '2'}})
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=20000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 2
    # 2. 10001 → 400
    st, r = ctx.api('/api/settings', 'PUT', {'engine': {'max_loop_multiplier': '10001'}})
    assert st == 400
    # 3. 0=不限制 → 9 次
    ctx.api('/api/settings', 'PUT', {'engine': {'max_loop_multiplier': '0'}})
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=40000)
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 9


# ---------- E3 超时 ----------

def test_tc_e3a_single_op_timeout(ctx, page, server):
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e3a', 'bash', 'sleep 5', timeout_seconds=1)
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': WS})
    run_id = r['runId']
    t0 = time.time()
    body = wait_terminal(page.context, server.base, run_id, timeout=10000)
    assert body['status'] == 'timeout'
    assert time.time() - t0 < 4.5   # ≈1s 终止，不再等 5s
    st, d = ctx.api('/api/runs/%s' % run_id)
    assert d['steps'][0]['timedOut'] is True
    assert d['steps'][0]['timeoutMs'] == 1000
    # 3. 运行历史展示 ⏱ 超时
    page.goto(server.url('index.html'))
    wait_for(lambda: '⏱' in page.locator('tbody tr', has_text='op_e3a').first.inner_text())


def test_tc_e3b_workflow_node_timeout(ctx, page, server):
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op_t = create_op(ctx, 'op_e3b_timeout', 'bash', 'sleep 5', timeout_seconds=1)
    op_ok = create_op(ctx, 'op_e3b_next', 'bash', 'echo next', 30)
    wf = create_workflow(ctx, 'wf_e3b', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_timeout', 'op', opId=op_t['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_next', 'op', opId=op_ok['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
        {'from': 'c' * 32, 'to': 'd' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=10000)
    assert body['status'] == 'failed'
    st, d = ctx.api('/api/runs/%s' % run_id)
    assert d['timeoutStepId'] is None and d['timeoutOpName'] is None
    b_steps = [s for s in d['steps'] if s['stepId'] == 'b' * 32]
    assert b_steps and b_steps[-1]['timedOut'] is True
    assert not [s for s in d['steps'] if s['opName'] == 'op_e3b_next']
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True and cr['retryAnchors'][0]['reason'] == 'timeout_no_outgoing', cr
    # 执行详情：A 橙框 / B ⚪
    page.goto(server.url('index.html'))
    wait_for(lambda: any('wf_e3b' in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text='wf_e3b').first.locator('a.run-name').click()
    wait_for(lambda: page.locator('#view-wf-detail').is_visible())
    assert page.locator('#view-wf-detail .dag-node.st-timeout').count() == 1


def test_tc_e3c_loop_timeout(ctx, page, server):
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    a_op = create_op(ctx, 'op_e3c_a', 'bash', 'sleep 5', timeout_seconds=1)
    c_op = create_op(ctx, 'op_e3c_c', 'bash', 'echo c_ok', 30)
    retry = {'on': 'failure', 'max': 3, 'backoff': 'constant', 'interval': 50}
    wf = create_workflow(ctx, 'wf_e3c', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_a', 'op', opId=a_op['opId'], opVersion=1, clientId=bash_id, bindings={}, retry=retry),
        node('c' * 32, 'node_c', 'op', opId=c_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_failure'},
        {'from': 'c' * 32, 'to': 'b' * 32, 'condition': 'always'},
        {'from': 'b' * 32, 'to': 'd' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=10000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert a_steps and all(s['timedOut'] is True for s in a_steps)


def test_tc_e3d_retry_after_timeout(ctx, page, server):
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    a_op = create_op(ctx, 'op_e3d', 'bash', 'sleep 5', timeout_seconds=1)
    wf = create_workflow(ctx, 'wf_e3d', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_a', 'op', opId=a_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    wait_terminal(page.context, server.base, run_id, timeout=10000)
    # 新语义：Workflow 节点超时按失败出边处理，无失败出边时 Run failed，锚点为超时节点
    st, body = ctx.api('/api/runs/%s' % run_id)
    assert body['status'] == 'failed'
    # 1. can-retry = true
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True, cr
    st, runs = ctx.api('/api/runs')
    listed = [r for r in runs['items'] if r['runId'] == run_id][0]
    assert listed['canRetry'] is True and listed['canRetryReason'] is None, listed
    # 2. 手动重试 → 从 A 开始
    st, r = ctx.api('/api/runs/%s/retry' % run_id, 'POST')
    assert st == 200
    new = wait_terminal(page.context, server.base, r['runId'], timeout=10000)
    assert new['triggeredBy'] == 'retry'
    assert new['retryFromStepId'] == 'b' * 32


def test_tc_e3e_timeout_not_on_failed(ctx, page, server):
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    a_op = create_op(ctx, 'op_e3e', 'bash', 'sleep 5', timeout_seconds=1)
    wf = create_workflow(ctx, 'wf_e3e', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_a', 'op', opId=a_op['opId'], opVersion=1, clientId=bash_id,
             bindings={}, retry={'on': 'failure', 'max': 3, 'backoff': 'constant', 'interval': 50}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=10000)
    assert body['status'] == 'failed'
    a_steps = [s for s in _steps(ctx, run_id) if s['stepId'] == 'b' * 32]
    assert len(a_steps) == 1 and a_steps[0]['retrySeq'] == 1   # 无自动重试

def test_tc_e4a_parallel_two_anchors(ctx, page, server):
    """并行两个失败节点：两个都成为锚点，重试同时从两个节点恢复。"""
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e4_fail', 'bash', 'exit 1', 30)
    wf = create_workflow(ctx, 'wf_e4a', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_b', 'op', opId=op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_c', 'op', opId=op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'a' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=15000)
    assert body['status'] == 'failed', body
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True, cr
    assert len(cr['retryAnchors']) == 2 and len(cr['retryStepIds']) == 2, cr
    assert {a['reason'] for a in cr['retryAnchors']} == {'failed_no_outgoing'}, cr

    # API-006：客户端传入的 retryFromStepIds 必须被忽略，服务端以锚点为准
    st, r = ctx.api('/api/runs/%s/retry' % run_id, 'POST', {'retryFromStepIds': ['bogus']})
    assert st == 200, (st, r)
    new = wait_terminal(page.context, server.base, r['runId'], timeout=15000)
    assert new['status'] == 'failed'
    assert set(new['retryFromStepIds']) == set(cr['retryStepIds']), new


def test_tc_e4b_success_dead_end_anchor(ctx, page, server):
    """成功但无出边：Run failed，成功节点仍是重试起点。"""
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e4_ok', 'bash', 'echo ok', 30)
    wf = create_workflow(ctx, 'wf_e4b', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_ok', 'op', opId=op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=15000)
    assert body['status'] == 'failed', body
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True and len(cr['retryAnchors']) == 1, cr
    a = cr['retryAnchors'][0]
    assert (a['stepId'], a['status'], a['reason']) == ('b' * 32, 'success', 'success_no_outgoing'), a

def test_tc_e4c_graceful_cancel_synthetic_anchor(ctx, page, server):
    """普通取消：运行中节点自然成功后，直接后继成为合成取消锚点。"""
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    slow = create_op(ctx, 'op_e4_slow', 'bash', 'sleep 3', 30)
    nxt = create_op(ctx, 'op_e4_next', 'bash', 'echo next', 30)
    wf = create_workflow(ctx, 'wf_e4c', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_slow', 'op', opId=slow['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_next', 'op', opId=nxt['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
        {'from': 'c' * 32, 'to': 'd' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running', timeout=8000)
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, run_id, timeout=15000)
    assert body['status'] == 'cancelled', body
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True, cr
    anchors = {a['stepId']: a for a in cr['retryAnchors']}
    assert 'c' * 32 in anchors, cr
    assert anchors['c' * 32]['synthetic'] is True and anchors['c' * 32]['reason'] == 'cancelled_successor', cr
    assert 'd' * 32 not in anchors, cr

def test_tc_e4d_force_terminate_running_anchor(ctx, page, server):
    """强制终止：仅运行中被 kill 的节点成为 cancelled_running 锚点。"""
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    slow = create_op(ctx, 'op_e4_force_slow', 'bash', 'sleep 3', 30)
    nxt = create_op(ctx, 'op_e4_force_next', 'bash', 'echo next', 30)
    wf = create_workflow(ctx, 'wf_e4d', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_slow', 'op', opId=slow['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_next', 'op', opId=nxt['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('d' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
        {'from': 'b' * 32, 'to': 'c' * 32, 'condition': 'on_success'},
        {'from': 'c' * 32, 'to': 'd' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running', timeout=8000)
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, run_id, timeout=15000)
    assert body['status'] == 'cancelled', body
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is True, cr
    anchors = {a['stepId']: a for a in cr['retryAnchors']}
    assert set(anchors) == {'b' * 32}, cr
    assert anchors['b' * 32]['status'] == 'cancelled' and anchors['b' * 32]['reason'] == 'cancelled_running', cr


def test_tc_e4e_empty_anchors_retry_rejected(ctx, page, server):
    """API-005：failed Run 但锚点为空时不可重试。"""
    _bash_client(ctx)
    bash_id = client_id_of(ctx, 'bash-e')
    op = create_op(ctx, 'op_e4_empty', 'bash', 'exit 1', 30)
    wf = create_workflow(ctx, 'wf_e4e', [
        node('a' * 32, 'node_start', 'start'),
        node('b' * 32, 'node_fail', 'op', opId=op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node('c' * 32, 'node_end', 'end'),
    ], [
        {'from': 'a' * 32, 'to': 'b' * 32, 'condition': 'on_success'},
    ])
    run_id = _run_wf(ctx, wf)
    body = wait_terminal(page.context, server.base, run_id, timeout=15000)
    assert body['status'] == 'failed', body
    db_path = os.path.join(server.run_dir, 'data', 'data.db')
    conn = sqlite3.connect(db_path, timeout=10)
    try:
        conn.execute('DELETE FROM run_retry_anchors WHERE run_id=?', (run_id,))
        conn.commit()
    finally:
        conn.close()
    st, cr = ctx.api('/api/runs/%s/can-retry' % run_id)
    assert cr['canRetry'] is False and cr['retryAnchors'] == [], cr
    st, r = ctx.api('/api/runs/%s/retry' % run_id, 'POST')
    assert st == 409 and r['error']['code'] == 'RETRY_NOT_ALLOWED', (st, r)
